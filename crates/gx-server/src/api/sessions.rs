use crate::{
    api::agents,
    auth::Actor,
    error::{bad, ApiResult, AppError},
    runtime::{self, tools::AgentRow},
    state::AppState,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    response::Response,
    Json,
};
use gx_llm::ContentBlock;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(runtime::SessionRow, AgentRow, Option<Uuid>)> {
    let s: (Uuid, Uuid, Uuid, String, String, String, Option<Uuid>) =
        sqlx::query_as("SELECT id, agent_id, org_id, kind, title, status, created_by FROM sessions WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("session".into()))?;
    let (agent, acc) = agents::load(st, actor, s.1).await?;
    // Chats are private to the person who started them (and org admins).
    if s.3 == "chat" && s.6 != Some(actor.user_id) && !acc.is_admin() {
        return Err(crate::error::forbidden());
    }
    Ok((runtime::SessionRow { id: s.0, agent_id: s.1, org_id: s.2, kind: s.3, title: s.4, status: s.5 }, agent, s.6))
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (s, agent, _) = load(&st, &actor, id).await?;
    let history = runtime::load_history(&st, id).await?;
    let calls: Vec<(String, Option<String>, Option<i32>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT t.id, v.name, t.duration_ms, t.started_at FROM tool_calls t LEFT JOIN vms v ON v.id = t.vm_id WHERE t.session_id = $1",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let extra: (Option<String>, i64, i64, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as("SELECT error, input_tokens, output_tokens, created_at FROM sessions WHERE id = $1")
            .bind(id)
            .fetch_one(&st.db)
            .await?;
    let compactions: Vec<(i64, i64, String, i64, i64, bool, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT id, through_message_id, summary, tokens_before, tokens_after, fallback, created_at
         FROM session_compactions WHERE session_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let approvals = super::approvals::for_session(&st, &actor, id).await?;
    // Subagents this session started, and the session that started this one.
    let children: Vec<(Uuid, Option<String>, String, String, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT s.id, s.parent_tool_call_id, a.name, s.status, s.error, s.input_tokens + s.output_tokens,
                (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id AND m.role = 'assistant')
         FROM sessions s JOIN agents a ON a.id = s.agent_id WHERE s.parent_session_id = $1 ORDER BY s.created_at",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let parent: Option<(Uuid, String, String, Option<Value>)> = sqlx::query_as(
        "SELECT p.id, a.name, p.title, s.limits FROM sessions s JOIN sessions p ON p.id = s.parent_session_id
         JOIN agents a ON a.id = p.agent_id WHERE s.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    // The final answer, for API callers polling a task.
    let result = history
        .iter()
        .rev()
        .find(|(_, m)| m.role == gx_llm::Role::Assistant)
        .map(|(_, m)| m.text())
        .filter(|t| !t.is_empty());
    Ok(Json(json!({
        "id": s.id, "agent": { "id": agent.id, "name": agent.name, "model": agent.model },
        "kind": s.kind, "title": s.title, "status": s.status, "error": extra.0,
        "input_tokens": extra.1, "output_tokens": extra.2, "created_at": extra.3,
        "result": result,
        "messages": history.into_iter().map(|(mid, m)| json!({ "id": mid, "role": m.role, "content": m.content })).collect::<Vec<_>>(),
        "approvals": approvals,
        "children": children.into_iter().map(|(cid, call, agent, status, error, tokens, turns)| json!({
            "id": cid, "tool_call_id": call, "agent": agent, "status": status, "error": error, "tokens": tokens, "turns": turns,
        })).collect::<Vec<_>>(),
        "parent": parent.map(|(pid, agent, title, limits)| json!({ "id": pid, "agent": agent, "title": title, "limits": limits })),
        "compactions": compactions.into_iter().map(|(cid, through, summary, before, after, fallback, at)| json!({
            "id": cid, "through_message_id": through, "summary": summary, "tokens_before": before,
            "tokens_after": after, "fallback": fallback, "created_at": at,
        })).collect::<Vec<_>>(),
        "tool_calls": calls.into_iter().map(|(cid, vm, ms, at)| json!({ "id": cid, "vm": vm, "duration_ms": ms, "started_at": at })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct SendBody {
    text: String,
    /// Optional images: [{ media_type, data(base64) }]
    #[serde(default)]
    images: Vec<ImageIn>,
}

#[derive(Deserialize)]
pub struct ImageIn {
    media_type: String,
    data: String,
}

pub async fn send(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SendBody>,
) -> ApiResult<Json<Value>> {
    let (s, _, _) = load(&st, &actor, id).await?;
    if b.text.trim().is_empty() && b.images.is_empty() {
        return Err(bad("message is empty"));
    }
    if s.kind == "delegate" {
        return Err(bad("this is a subagent's session; reply in the session that started it"));
    }
    if s.status == "running" || s.status == "queued" {
        return Err(AppError::Conflict("the agent is still working on this session; wait or cancel first".into()));
    }
    if s.status == "waiting" {
        // Replying instead of deciding denies what waits; the agent sees the reply next.
        runtime::approvals::deny_pending(&st, id, Some(actor.user_id), "The user replied instead of approving.")
            .await?;
    }
    let mut content: Vec<ContentBlock> = b
        .images
        .into_iter()
        .filter(|i| ["image/png", "image/jpeg", "image/gif", "image/webp"].contains(&i.media_type.as_str()))
        .map(|i| ContentBlock::Image { media_type: i.media_type, data: i.data })
        .collect();
    if !b.text.trim().is_empty() {
        content.push(ContentBlock::Text { text: b.text });
    }
    runtime::submit(&st, id, content).await?;
    Ok(Json(json!({ "ok": true, "status": "queued" })))
}

pub async fn cancel(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (s, _, _) = load(&st, &actor, id).await?;
    let running = st.runtime.cancel(id);
    // Queued but not started: drop the task.
    sqlx::query("UPDATE tasks SET status = 'cancelled' WHERE session_id = $1 AND status = 'queued'")
        .bind(id)
        .execute(&st.db)
        .await?;
    let denied = runtime::approvals::deny_pending(&st, id, Some(actor.user_id), "Cancelled.").await?;
    if !running {
        sqlx::query(
            "UPDATE sessions SET status = 'idle' WHERE id = $1 AND (status = 'queued' OR ($2 AND status = 'waiting'))",
        )
        .bind(id)
        .bind(denied > 0 || s.status == "waiting")
        .execute(&st.db)
        .await?;
        st.runtime.emit(id, json!({ "type": "status", "status": "idle" }));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (s, agent, created_by) = load(&st, &actor, id).await?;
    let acc = crate::rbac::org_access(&st.db, &actor, s.org_id).await?;
    if created_by != Some(actor.user_id) && !acc.can_manage(agent.team_id, agent.created_by) {
        return Err(crate::error::forbidden());
    }
    st.runtime.cancel(id);
    sqlx::query("DELETE FROM sessions WHERE id = $1").bind(id).execute(&st.db).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Live events for a session: status, text_delta, tool_start, tool_call, tool_result,
/// message, error, done.
pub async fn events(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (s, _, _) = load(&st, &actor, id).await?;
    Ok(ws.on_upgrade(move |socket| pump(st, socket, id, s.status)))
}

async fn pump(st: AppState, mut ws: WebSocket, id: Uuid, status: String) {
    let mut rx = st.runtime.subscribe(id);
    if ws.send(Message::Text(json!({ "type": "status", "status": status }).to_string().into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(v) => if ws.send(Message::Text(v.to_string().into())).await.is_err() { return },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Client missed events; tell it to refetch the session.
                    if ws.send(Message::Text(json!({ "type": "resync" }).to_string().into())).await.is_err() { return }
                }
                Err(_) => return,
            },
            msg = ws.recv() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            },
        }
    }
}
