//! The organization's skill library. Org admins add and edit skills (like other
//! org-wide resources); people who manage an agent may publish or discard what it
//! drafted.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, forbidden, ApiResult, AppError},
    rbac::{org_access, Access},
    runtime::{harness::Harness, skills},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

type Time = chrono::DateTime<chrono::Utc>;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    org_id: Uuid,
    name: String,
    description: String,
    body: String,
    status: String,
    source: String,
    created_by: Option<Uuid>,
    created_by_name: Option<String>,
    created_by_agent: Option<Uuid>,
    agent_name: Option<String>,
    pending_description: Option<String>,
    pending_body: Option<String>,
    pending_agent_name: Option<String>,
    pending_at: Option<Time>,
    use_count: i32,
    last_used_at: Option<Time>,
    created_at: Time,
    updated_at: Time,
    learned_from_session: Option<Uuid>,
}

const SELECT: &str = "SELECT s.id, s.org_id, s.name, s.description, s.body, s.status, s.source, s.created_by,
        u.name AS created_by_name, s.created_by_agent, a.name AS agent_name, s.pending_description, s.pending_body,
        pa.name AS pending_agent_name, s.pending_at, s.use_count, s.last_used_at, s.created_at, s.updated_at,
        s.learned_from_session
     FROM skills s LEFT JOIN users u ON u.id = s.created_by LEFT JOIN agents a ON a.id = s.created_by_agent
     LEFT JOIN agents pa ON pa.id = s.pending_agent";

/// The org's agents with the skills each sees (None: every published skill).
async fn agent_choices(st: &AppState, org: Uuid) -> ApiResult<Vec<(Uuid, String, Option<Vec<Uuid>>)>> {
    let rows: Vec<(Uuid, String, Value)> =
        sqlx::query_as("SELECT id, name, harness FROM agents WHERE org_id = $1 ORDER BY name")
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    Ok(rows.into_iter().map(|(id, name, h)| (id, name, Harness::from_json(&h).skills)).collect())
}

/// Whether the person may edit this skill: admins and its author, and for agent
/// writing (a draft or a proposed change) people who manage the agent.
async fn can_edit(st: &AppState, acc: &Access, r: &Row) -> ApiResult<bool> {
    if acc.is_admin() || (r.created_by.is_some() && r.created_by == Some(acc.user_id)) {
        return Ok(true);
    }
    let agent: Option<Uuid> = sqlx::query_scalar("SELECT COALESCE(pending_agent, CASE WHEN status = 'draft' THEN created_by_agent END) FROM skills WHERE id = $1")
        .bind(r.id)
        .fetch_one(&st.db)
        .await?;
    let Some(agent) = agent else { return Ok(false) };
    let a: Option<(Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("SELECT team_id, created_by FROM agents WHERE id = $1")
            .bind(agent)
            .fetch_optional(&st.db)
            .await?;
    Ok(a.is_some_and(|(team, by)| acc.can_manage(team, by)))
}

fn row_json(r: &Row, agents: &[(Uuid, String, Option<Vec<Uuid>>)], full: bool, can_edit: bool) -> Value {
    let using: Vec<Value> = agents
        .iter()
        .filter(|(_, _, chosen)| chosen.as_ref().is_none_or(|c| c.contains(&r.id)))
        .map(|(id, name, chosen)| json!({ "id": id, "name": name, "all": chosen.is_none() }))
        .collect();
    let mut v = json!({
        "id": r.id, "name": r.name, "description": r.description, "status": r.status, "source": r.source,
        "author": r.agent_name.clone().or(r.created_by_name.clone()),
        "author_kind": if r.created_by_agent.is_some() { "agent" } else { "person" },
        "pending": r.pending_body.as_ref().map(|_| json!({ "agent": r.pending_agent_name, "at": r.pending_at })),
        "use_count": r.use_count, "last_used_at": r.last_used_at, "created_at": r.created_at, "updated_at": r.updated_at,
        "agent_count": using.len(), "chars": r.body.chars().count(),
        "learned_from": r.learned_from_session,
    });
    if full {
        v["body"] = json!(r.body);
        v["pending"] = r.pending_body.as_ref().map_or(Value::Null, |b| {
            json!({ "agent": r.pending_agent_name, "at": r.pending_at, "body": b, "description": r.pending_description })
        });
        v["agents"] = json!(using);
        v["can_edit"] = json!(can_edit);
    }
    v
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let rows: Vec<Row> =
        sqlx::query_as(&format!("{SELECT} WHERE s.org_id = $1 ORDER BY s.name")).bind(org).fetch_all(&st.db).await?;
    let agents = agent_choices(&st, org).await?;
    Ok(Json(json!({
        "skills": rows.iter().map(|r| row_json(r, &agents, false, false)).collect::<Vec<_>>(),
        "can_create": acc.is_admin(),
    })))
}

/// Drafts and proposed changes the person may publish or discard, in full.
/// Those written by the agents in `not_by` are left out.
pub(super) async fn waiting(st: &AppState, acc: &Access, not_by: &[Uuid]) -> ApiResult<Vec<Value>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "{SELECT} WHERE s.org_id = $1 AND (s.status = 'draft' OR s.pending_body IS NOT NULL)
           AND NOT COALESCE(CASE WHEN s.status = 'draft' THEN s.created_by_agent ELSE s.pending_agent END = ANY($2), FALSE)
         ORDER BY s.name"
    ))
    .bind(acc.org_id)
    .bind(not_by)
    .fetch_all(&st.db)
    .await?;
    let agents = agent_choices(st, acc.org_id).await?;
    let mut out = Vec::new();
    for r in rows {
        if can_edit(st, acc, &r).await? {
            let mut v = row_json(&r, &agents, true, true);
            v["type"] = json!("skill");
            out.push(v);
        }
    }
    Ok(out)
}

async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Row, Access)> {
    let r: Row = sqlx::query_as(&format!("{SELECT} WHERE s.id = $1"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("skill".into()))?;
    let acc = org_access(&st.db, actor, r.org_id).await?;
    Ok((r, acc))
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, acc) = load(&st, &actor, id).await?;
    let agents = agent_choices(&st, r.org_id).await?;
    let edit = can_edit(&st, &acc, &r).await?;
    Ok(Json(row_json(&r, &agents, true, edit)))
}

#[derive(Deserialize)]
pub struct CreateBody {
    name: Option<String>,
    description: Option<String>,
    body: Option<String>,
    /// A whole SKILL.md instead of the three fields.
    skill_md: Option<String>,
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    acc.require_admin()?;
    let (name, desc, body, source) = match b.skill_md {
        Some(md) => {
            let (n, d, b) = skills::parse_skill_md(&md).map_err(bad)?;
            (n, d, b, "import")
        }
        None => {
            let (n, d, body) =
                (b.name.unwrap_or_default(), b.description.unwrap_or_default(), b.body.unwrap_or_default());
            skills::validate(n.trim(), d.trim(), &body).map_err(bad)?;
            (n.trim().to_string(), d.trim().to_string(), body, "person")
        }
    };
    let id = Uuid::new_v4();
    let r = sqlx::query(
        "INSERT INTO skills (id, org_id, name, description, body, source, created_by) VALUES ($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (org_id, name) DO NOTHING",
    )
    .bind(id)
    .bind(org)
    .bind(&name)
    .bind(&desc)
    .bind(&body)
    .bind(source)
    .bind(actor.user_id)
    .execute(&st.db)
    .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::Conflict(format!("a skill named {name} exists")));
    }
    audit::record(
        &st.db,
        Some(org),
        By::User(&actor),
        if source == "import" { "skill.import" } else { "skill.create" },
        &name,
    )
    .await;
    Ok(Json(json!({ "id": id, "name": name })))
}

#[derive(Deserialize)]
pub struct UpdateBody {
    name: Option<String>,
    description: Option<String>,
    body: Option<String>,
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let (r, acc) = load(&st, &actor, id).await?;
    if !can_edit(&st, &acc, &r).await? {
        return Err(forbidden());
    }
    let name = b.name.map(|n| n.trim().to_string()).unwrap_or(r.name.clone());
    let desc = b.description.map(|d| d.trim().to_string()).unwrap_or(r.description.clone());
    let body = b.body.unwrap_or(r.body.clone());
    skills::validate(&name, &desc, &body).map_err(bad)?;
    sqlx::query("UPDATE skills SET name = $2, description = $3, body = $4, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(&desc)
        .bind(&body)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(r.org_id), By::User(&actor), "skill.update", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// Make a draft live, or apply the change an agent proposed.
pub async fn publish(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, acc) = load(&st, &actor, id).await?;
    if !can_edit(&st, &acc, &r).await? {
        return Err(forbidden());
    }
    if r.status != "draft" && r.pending_body.is_none() {
        return Err(AppError::Conflict("nothing to publish".into()));
    }
    sqlx::query(
        "UPDATE skills SET status = 'active', description = COALESCE(pending_description, description),
            body = COALESCE(pending_body, body), pending_description = NULL, pending_body = NULL, pending_agent = NULL,
            pending_at = NULL, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .execute(&st.db)
    .await?;
    if r.status == "draft" {
        // The agent that drafted it uses it, also when it only sees chosen skills.
        if let Some(agent) = r.created_by_agent {
            sqlx::query(
                "UPDATE agents SET harness = jsonb_set(harness, '{skills}', (harness->'skills') || to_jsonb($2::text))
                 WHERE id = $1 AND jsonb_typeof(harness->'skills') = 'array' AND NOT (harness->'skills') ? $2",
            )
            .bind(agent)
            .bind(id.to_string())
            .execute(&st.db)
            .await?;
        }
    }
    audit::record(&st.db, Some(r.org_id), By::User(&actor), "skill.publish", &r.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// Delete a draft, or drop the change an agent proposed.
pub async fn discard(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, acc) = load(&st, &actor, id).await?;
    if !can_edit(&st, &acc, &r).await? {
        return Err(forbidden());
    }
    if r.status == "draft" {
        sqlx::query("DELETE FROM skills WHERE id = $1").bind(id).execute(&st.db).await?;
    } else if r.pending_body.is_some() {
        sqlx::query("UPDATE skills SET pending_description = NULL, pending_body = NULL, pending_agent = NULL, pending_at = NULL WHERE id = $1")
            .bind(id)
            .execute(&st.db)
            .await?;
    } else {
        return Err(AppError::Conflict("nothing to discard".into()));
    }
    audit::record(&st.db, Some(r.org_id), By::User(&actor), "skill.discard", &r.name).await;
    Ok(Json(json!({ "deleted": r.status == "draft" })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, acc) = load(&st, &actor, id).await?;
    if !(acc.is_admin() || r.created_by == Some(actor.user_id)) {
        return Err(forbidden());
    }
    sqlx::query("DELETE FROM skills WHERE id = $1").bind(id).execute(&st.db).await?;
    // Agents that chose it no longer list it.
    sqlx::query(
        "UPDATE agents SET harness = jsonb_set(harness, '{skills}', (harness->'skills') - $2)
         WHERE org_id = $1 AND jsonb_typeof(harness->'skills') = 'array'",
    )
    .bind(r.org_id)
    .bind(id.to_string())
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(r.org_id), By::User(&actor), "skill.delete", &r.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// The skill as a SKILL.md file.
pub async fn export(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
) -> ApiResult<impl axum::response::IntoResponse> {
    let (r, _) = load(&st, &actor, id).await?;
    let md = skills::to_skill_md(&r.name, &r.description, &r.body);
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}.SKILL.md\"", r.name)),
        ],
        md,
    ))
}
