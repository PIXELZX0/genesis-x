//! Tool calls waiting for a person: the organization's inbox and decisions.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    error::{ApiResult, AppError},
    rbac::org_access,
    runtime::approvals,
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct ListQuery {
    /// `pending` (default) or `decided`.
    status: Option<String>,
    limit: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    agent_id: Uuid,
    agent_name: String,
    team_id: Option<Uuid>,
    agent_created_by: Option<Uuid>,
    session_id: Uuid,
    kind: String,
    title: String,
    session_created_by: Option<Uuid>,
    started_by: Option<String>,
    tool_call_id: String,
    tool: String,
    input: Value,
    rule: String,
    status: String,
    note: Option<String>,
    decided_by: Option<String>,
    decided_at: Option<chrono::DateTime<chrono::Utc>>,
    created_at: chrono::DateTime<chrono::Utc>,
    expires_at: chrono::DateTime<chrono::Utc>,
}

const SELECT: &str = "SELECT a.id, g.id AS agent_id, g.name AS agent_name, g.team_id, g.created_by AS agent_created_by,
        s.id AS session_id, s.kind, s.title, s.created_by AS session_created_by, su.name AS started_by,
        a.tool_call_id, a.tool, a.input, a.rule, a.status, a.note, du.name AS decided_by, a.decided_at, a.created_at, a.expires_at
     FROM approvals a JOIN agents g ON g.id = a.agent_id JOIN sessions s ON s.id = a.session_id
     LEFT JOIN users su ON su.id = s.created_by LEFT JOIN users du ON du.id = a.decided_by";

fn row_json(r: Row, can_decide: bool) -> Value {
    json!({
        "id": r.id, "agent": { "id": r.agent_id, "name": r.agent_name },
        "session": { "id": r.session_id, "kind": r.kind, "title": r.title, "started_by": r.started_by },
        "tool_call_id": r.tool_call_id, "tool": r.tool, "input": r.input, "rule": r.rule, "status": r.status,
        "note": r.note, "decided_by": r.decided_by, "decided_at": r.decided_at, "created_at": r.created_at,
        "expires_at": r.expires_at, "can_decide": can_decide,
    })
}

/// Approvals the person may see: those of agents they manage, and those in sessions they started.
pub async fn list(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let pending = q.status.as_deref() != Some("decided");
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "{SELECT} WHERE a.org_id = $1 AND (a.status = 'pending') = $2 ORDER BY a.created_at DESC LIMIT $3"
    ))
    .bind(org)
    .bind(pending)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&st.db)
    .await?;
    let out: Vec<Value> = rows
        .into_iter()
        .filter_map(|r| {
            let manage = acc.can_view(r.team_id) && acc.can_manage(r.team_id, r.agent_created_by);
            (manage || r.session_created_by == Some(actor.user_id)).then(|| row_json(r, manage))
        })
        .collect();
    Ok(Json(json!(out)))
}

/// The approvals of one session, for its chat.
pub async fn for_session(st: &AppState, actor: &Actor, session: Uuid) -> ApiResult<Vec<Value>> {
    let rows: Vec<Row> = sqlx::query_as(&format!("{SELECT} WHERE a.session_id = $1 ORDER BY a.created_at"))
        .bind(session)
        .fetch_all(&st.db)
        .await?;
    let Some(first) = rows.first() else { return Ok(Vec::new()) };
    let (_, acc) = agents::load(st, actor, first.agent_id).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let manage = acc.can_manage(r.team_id, r.agent_created_by);
            row_json(r, manage)
        })
        .collect())
}

#[derive(Deserialize)]
pub struct DecideBody {
    approve: bool,
    note: Option<String>,
}

pub async fn decide(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<DecideBody>,
) -> ApiResult<Json<Value>> {
    let row: (Uuid, String) = sqlx::query_as("SELECT agent_id, tool FROM approvals WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("approval".into()))?;
    let (agent, acc) = agents::load(&st, &actor, row.0).await?;
    acc.require_manage(agent.team_id, agent.created_by)?;
    let note = b.note.as_deref().map(|n| n.chars().take(500).collect::<String>());
    let done = approvals::decide(&st, id, b.approve, Some(actor.user_id), note.as_deref()).await?;
    if done.is_none() {
        return Err(AppError::Conflict("this call was already decided".into()));
    }
    audit::record(
        &st.db,
        Some(agent.org_id),
        By::User(&actor),
        if b.approve { "approval.approve" } else { "approval.deny" },
        &format!("{} · {}", agent.name, row.1),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}
