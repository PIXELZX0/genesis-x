//! Tool calls waiting for a person: the organization's inbox and decisions, the
//! answers to agents' questions and requests for a secret, and the screen of a computer
//! handed over. The people who manage an agent decide, except for its questions: those
//! are for whoever it talks with.
use crate::{
    api::{agents, sessions, vault as vault_api, vms},
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    runtime::{approvals, question},
    state::AppState,
    vault, vmops,
};
use axum::{
    extract::{ws::WebSocketUpgrade, Path, Query, State},
    response::Response,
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
    request: String,
    vm_id: Option<Uuid>,
    vm_name: Option<String>,
    result: Option<Value>,
}

const SELECT: &str = "SELECT a.id, g.id AS agent_id, g.name AS agent_name, g.team_id, g.created_by AS agent_created_by,
        s.id AS session_id, s.kind, s.title, s.created_by AS session_created_by, su.name AS started_by,
        a.tool_call_id, a.tool, a.input, a.rule, a.status, a.note, du.name AS decided_by, a.decided_at, a.created_at, a.expires_at,
        a.kind AS request, a.vm_id, v.name AS vm_name, a.result
     FROM approvals a JOIN agents g ON g.id = a.agent_id JOIN sessions s ON s.id = a.session_id
     LEFT JOIN users su ON su.id = s.created_by LEFT JOIN users du ON du.id = a.decided_by
     LEFT JOIN vms v ON v.id = a.vm_id";

fn row_json(r: Row, can_decide: bool) -> Value {
    json!({
        "id": r.id, "agent": { "id": r.agent_id, "name": r.agent_name, "team_id": r.team_id },
        "session": { "id": r.session_id, "kind": r.kind, "title": r.title, "started_by": r.started_by },
        "kind": r.request, "vm": r.vm_id.map(|id| json!({ "id": id, "name": r.vm_name })),
        "tool_call_id": r.tool_call_id, "tool": r.tool, "input": r.input, "rule": r.rule, "status": r.status,
        "note": r.note, "decided_by": r.decided_by, "decided_at": r.decided_at, "created_at": r.created_at,
        "expires_at": r.expires_at, "can_decide": can_decide, "result": r.result,
    })
}

/// Approvals the person may see: those of agents they manage, and those in sessions they
/// started. A question in a chat is only for the person who started it.
pub async fn list(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let pending = q.status.as_deref() != Some("decided");
    Ok(Json(json!(visible(&st, &actor, org, pending, q.limit.unwrap_or(100)).await?)))
}

/// The approvals someone sees: those they may decide, and those of sessions they started.
pub async fn visible(st: &AppState, actor: &Actor, org: Uuid, pending: bool, limit: i64) -> ApiResult<Vec<Value>> {
    let acc = org_access(&st.db, actor, org).await?;
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "{SELECT} WHERE a.org_id = $1 AND (a.status = 'pending') = $2 ORDER BY a.created_at DESC LIMIT $3"
    ))
    .bind(org)
    .bind(pending)
    .bind(limit.clamp(1, 500))
    .fetch_all(&st.db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let mine = r.session_created_by == Some(actor.user_id);
            let manage = acc.can_view(r.team_id) && acc.can_manage(r.team_id, r.agent_created_by);
            if r.request == "question" {
                return (mine || (manage && r.kind != "chat")).then(|| row_json(r, true));
            }
            (manage || mine).then(|| row_json(r, manage))
        })
        .collect())
}

/// The approvals of one session, for its chat. Whoever may see the chat may write in it,
/// and so answer its questions.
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
            let decides = r.request == "question" || acc.can_manage(r.team_id, r.agent_created_by);
            row_json(r, decides)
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
    let (agent_id, session, tool, kind): (Uuid, Uuid, String, String) =
        sqlx::query_as("SELECT agent_id, session_id, tool, kind FROM approvals WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("approval".into()))?;
    let (agent, acc) = agents::load(&st, &actor, agent_id).await?;
    if kind == "question" {
        sessions::load(&st, &actor, session).await?;
        if b.approve {
            return Err(bad("answer a question by picking an option or writing an answer"));
        }
    } else {
        acc.require_manage(agent.team_id, agent.created_by)?;
    }
    if kind == "secret" && b.approve {
        return Err(bad("answer a request for a secret by saving one to the vault, or choosing one"));
    }
    let note = b.note.as_deref().map(|n| n.chars().take(500).collect::<String>());
    let done = approvals::decide(&st, id, b.approve, Some(actor.user_id), note.as_deref()).await?;
    if done.is_none() {
        return Err(AppError::Conflict("this call was already decided".into()));
    }
    let action = match (kind.as_str(), b.approve) {
        ("takeover", true) => "takeover.done",
        ("takeover", false) => "takeover.decline",
        ("secret", _) => "secret.decline",
        ("question", _) => "question.skip",
        (_, true) => "approval.approve",
        (_, false) => "approval.deny",
    };
    audit::record(&st.db, Some(agent.org_id), By::User(&actor), action, &format!("{} · {tool}", agent.name)).await;
    Ok(Json(json!({ "ok": true })))
}

/// A pending request of the given kind, with its agent and the caller's right to answer it.
async fn pending_request(
    st: &AppState,
    actor: &Actor,
    id: Uuid,
    kind: &str,
) -> ApiResult<(crate::runtime::tools::AgentRow, crate::rbac::Access, Value, Option<Uuid>)> {
    let row: (Uuid, String, String, Value, Option<Uuid>) =
        sqlx::query_as("SELECT agent_id, kind, status, input, vm_id FROM approvals WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("request".into()))?;
    let (agent_id, k, status, input, vm) = row;
    if k != kind {
        return Err(AppError::NotFound("request".into()));
    }
    let (agent, acc) = agents::load(st, actor, agent_id).await?;
    acc.require_manage(agent.team_id, agent.created_by)?;
    if status != "pending" {
        return Err(AppError::Conflict("this request was already answered".into()));
    }
    Ok((agent, acc, input, vm))
}

#[derive(Deserialize)]
pub struct AnswerBody {
    /// One for each question, in the order they were asked.
    answers: Vec<question::Answer>,
}

/// `POST /api/approvals/{id}/answer`: answer an agent's questions, and the run goes on.
/// For whoever may write in the session.
pub async fn answer_question(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<AnswerBody>,
) -> ApiResult<Json<Value>> {
    let (session, status, input): (Uuid, String, Value) =
        sqlx::query_as("SELECT session_id, status, input FROM approvals WHERE id = $1 AND kind = 'question'")
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("question".into()))?;
    let (_, agent, _) = sessions::load(&st, &actor, session).await?;
    let answered = || AppError::Conflict("this question was already answered".into());
    if status != "pending" {
        return Err(answered());
    }
    let result = question::result(&input, &b.answers).map_err(bad)?;
    approvals::fulfil(&st, id, actor.user_id, &result, None).await?.ok_or_else(answered)?;
    audit::record(&st.db, Some(agent.org_id), By::User(&actor), "question.answer", &agent.name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SecretBody {
    /// Give an item the person manages instead of saving a new one.
    item_id: Option<Uuid>,
    #[serde(flatten)]
    item: vault_api::ItemBody,
    note: Option<String>,
}

/// `POST /api/approvals/{id}/secret`: answer an agent's request for a secret. A new
/// item is saved like one made in the vault (personal unless the body says otherwise);
/// either way it is given to the agent, and the run goes on. The agent learns the
/// item's name, never its secret.
pub async fn answer_secret(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(mut b): Json<SecretBody>,
) -> ApiResult<Json<Value>> {
    let (agent, acc, input, _) = pending_request(&st, &actor, id, "secret").await?;
    let (item, existing) = match b.item_id {
        Some(item) => {
            // Picking needs the vault open, as seeing its items does.
            vault::require_unlocked(&st, &actor).await?;
            let it = vault::fetch(&st.db, item).await?.ok_or_else(|| AppError::NotFound("vault item".into()))?;
            if it.org_id != agent.org_id || !vault::can_manage(&acc, &it) {
                return Err(AppError::Forbidden(format!("you cannot give {} to agents", it.name)));
            }
            (it, true)
        }
        None => {
            // What the agent asked for, unless the person changed it. Saving needs no
            // open vault: it shows nothing.
            b.item.kind = Some(input["kind"].as_str().unwrap_or("login").to_string());
            if b.item.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                b.item.name = input["name"].as_str().map(str::to_string);
            }
            if b.item.kind.as_deref() == Some("login")
                && b.item.secret.as_deref().unwrap_or("").is_empty()
                && b.item.totp.as_deref().unwrap_or("").trim().is_empty()
            {
                return Err(bad("enter the password"));
            }
            b.item.agents = None;
            let new = vault_api::insert(&st, &actor, &acc, agent.org_id, &b.item).await?;
            (vault::fetch(&st.db, new).await?.ok_or_else(|| AppError::NotFound("vault item".into()))?, false)
        }
    };
    let granted = sqlx::query(
        "INSERT INTO agent_vault_items (agent_id, item_id, granted_by) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(agent.id)
    .bind(item.id)
    .bind(actor.user_id)
    .execute(&st.db)
    .await?
    .rows_affected()
        > 0;
    let result = json!({
        "item_id": item.id, "name": item.name, "kind": item.kind, "existing": existing,
        "sites": item.sites, "username": item.username,
        "env": (item.kind == "api_key").then(|| item.env()),
    });
    let note = b.note.as_deref().map(|n| n.chars().take(500).collect::<String>());
    if approvals::fulfil(&st, id, actor.user_id, &result, note.as_deref()).await?.is_none() {
        // Answered meanwhile (or expired): take back what this answer gave.
        if !existing {
            sqlx::query("DELETE FROM vault_items WHERE id = $1").bind(item.id).execute(&st.db).await?;
        } else if granted {
            sqlx::query("DELETE FROM agent_vault_items WHERE agent_id = $1 AND item_id = $2")
                .bind(agent.id)
                .bind(item.id)
                .execute(&st.db)
                .await?;
        }
        return Err(AppError::Conflict("this request was already answered".into()));
    }
    if granted {
        audit::record(
            &st.db,
            Some(agent.org_id),
            By::User(&actor),
            "vault.grant",
            &format!("{} → {}", item.name, agent.name),
        )
        .await;
    }
    audit::record(
        &st.db,
        Some(agent.org_id),
        By::User(&actor),
        "secret.give",
        &format!("{} · {}", agent.name, item.name),
    )
    .await;
    Ok(Json(json!({ "ok": true, "item": { "id": item.id, "name": item.name } })))
}

/// `GET /api/approvals/{id}/vnc`: the live screen of the computer an agent handed over,
/// for someone who may answer the request, while it waits.
pub async fn takeover_vnc(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (agent, _, _, vm) = pending_request(&st, &actor, id, "takeover").await?;
    let vm = vmops::get(&st, vm.ok_or_else(|| AppError::NotFound("computer".into()))?).await?;
    audit::record(
        &st.db,
        Some(agent.org_id),
        By::User(&actor),
        "takeover.screen",
        &format!("{} · {}", agent.name, vm.name),
    )
    .await;
    Ok(ws
        .protocols(["binary"])
        .on_upgrade(move |socket| vms::bridge(st, socket, vm, gx_proto::node::StreamTarget::Vnc)))
}
