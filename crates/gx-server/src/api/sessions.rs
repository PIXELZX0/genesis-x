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
use gx_llm::{ContentBlock, Role};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

/// Why people cannot write in a session of this kind, if they cannot.
pub(crate) fn not_for_people(kind: &str) -> Option<&'static str> {
    match kind {
        "delegate" => Some("this is a subagent's session; reply in the session that started it"),
        "room" => Some("this is an agent's session for a chat; write in the chat, and mention the agent"),
        "agent" => Some("this is a conversation between two agents; it goes on when the agent that writes in it does"),
        _ => None,
    }
}

pub(crate) async fn load(
    st: &AppState,
    actor: &Actor,
    id: Uuid,
) -> ApiResult<(runtime::SessionRow, AgentRow, Option<Uuid>)> {
    let s: (Uuid, Uuid, Uuid, String, String, String, Option<Uuid>) =
        sqlx::query_as("SELECT id, agent_id, org_id, kind, title, status, created_by FROM sessions WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("session".into()))?;
    let (agent, acc) = agents::load(st, actor, s.1).await?;
    // Chats are private to the person who started them (and org admins); an agent's
    // session for a chat room also to the people in that room.
    if matches!(s.3.as_str(), "chat" | "room" | "agent") && s.6 != Some(actor.user_id) && !acc.is_admin() {
        let in_room = s.3 == "room"
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM room_agents ra JOIN rooms r ON r.id = ra.room_id
                   WHERE ra.session_id = $1 AND (EXISTS (SELECT 1 FROM room_members m WHERE m.room_id = r.id AND m.user_id = $2)
                     OR (r.kind = 'team' AND EXISTS (SELECT 1 FROM team_members t WHERE t.team_id = r.team_id AND t.user_id = $2))))",
            )
            .bind(id)
            .bind(actor.user_id)
            .fetch_one(&st.db)
            .await?;
        if !in_room {
            return Err(crate::error::forbidden());
        }
    }
    Ok((runtime::SessionRow { id: s.0, org_id: s.2, kind: s.3, title: s.4, status: s.5 }, agent, s.6))
}

/// A session as `get` answers. Its messages, most of the answer and a megabyte in a long
/// chat, are written out as they are instead of being copied into a `Value` first.
#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    session: Value,
    messages: Vec<DetailMessage>,
}

#[derive(Serialize)]
struct DetailMessage {
    id: i64,
    role: Role,
    content: Vec<ContentBlock>,
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Detail>> {
    let (s, agent, created_by) = load(&st, &actor, id).await?;
    let history = runtime::load_history(&st, id).await?;
    type CallRow = (String, Option<String>, Option<i32>, chrono::DateTime<chrono::Utc>);
    let calls: Vec<CallRow> = sqlx::query_as(
        "SELECT t.id, v.name, t.duration_ms, t.started_at FROM tool_calls t LEFT JOIN vms v ON v.id = t.vm_id
         WHERE t.session_id = $1 AND t.parent_id IS NULL ORDER BY t.started_at",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    // The calls its scripts made, for the list under each script.
    let script_calls: Vec<(String, String, String, Value, bool, Option<i32>)> = sqlx::query_as(
        "SELECT parent_id, id, name, input, is_error, duration_ms FROM tool_calls
         WHERE session_id = $1 AND parent_id IS NOT NULL ORDER BY started_at",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let extra: (Option<String>, i64, i64, chrono::DateTime<chrono::Utc>, i64, i64, Option<Value>) = sqlx::query_as(
        "SELECT error, input_tokens, output_tokens, created_at, cache_read_tokens, cache_write_tokens, context FROM sessions WHERE id = $1",
    )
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
    let plan = runtime::plan::get(&st, id).await;
    let inbox = runtime::steer::pending(&st, id).await?;
    // Subagents this session started, and the session that started this one.
    let children: Vec<(Uuid, Option<String>, String, String, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT s.id, s.parent_tool_call_id, a.name, s.status, s.error, s.input_tokens + s.output_tokens,
                (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id AND m.role = 'assistant')
         FROM sessions s JOIN agents a ON a.id = s.agent_id WHERE s.parent_session_id = $1 ORDER BY s.created_at",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    // A fork's copied messages were written with the session, in one transaction.
    let forked: Option<(Option<Uuid>, Option<String>, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT s.forked_from_session_id, o.title, s.forked_from_message_id,
                (SELECT MAX(m.id) FROM messages m WHERE m.session_id = s.id AND m.created_at <= s.created_at)
         FROM sessions s
         LEFT JOIN sessions o ON o.id = s.forked_from_session_id WHERE s.id = $1 AND s.forked_from_message_id IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let channel: Option<(String, String, String)> = sqlx::query_as(&format!(
        "SELECT c.kind, c.name, {} FROM channel_threads t JOIN agent_channels c ON c.id = t.channel_id
         LEFT JOIN agent_plugins p ON p.id = c.plugin_id WHERE t.session_id = $1",
        crate::channels::SERVICE_SQL
    ))
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let parent: Option<(Uuid, String, String, Option<Value>)> = sqlx::query_as(
        "SELECT p.id, a.name, p.title, s.limits FROM sessions s JOIN sessions p ON p.id = s.parent_session_id
         JOIN agents a ON a.id = p.agent_id WHERE s.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    // Agents this session wrote to, by tool call, and who writes in it, for a
    // conversation between agents.
    let messaged: Vec<(String, Option<Uuid>, String, String)> = sqlx::query_as(
        "SELECT tool_call_id, conversation_id, to_agent_name, kind FROM agent_message_calls WHERE session_id = $1",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let peer: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT a.id, a.name FROM agent_conversations c JOIN agents a ON a.id = c.from_agent WHERE c.session_id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let room: Option<Uuid> = sqlx::query_scalar("SELECT room_id FROM room_agents WHERE session_id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?;
    let room = match room {
        Some(r) => {
            // An unnamed chat is called by who is in it.
            let mut name = crate::api::rooms::title_for_agents(&st.db, r).await?;
            if name.is_empty() {
                name = crate::api::rooms::people_names(&st.db, r).await?.join(", ");
            }
            Some((r, name))
        }
        None => None,
    };
    let model_rule: Option<String> = match agent.model_rule_id {
        Some(r) => {
            sqlx::query_scalar("SELECT name FROM model_rules WHERE id = $1").bind(r).fetch_optional(&st.db).await?
        }
        None => None,
    };
    // The final answer, for API callers polling a task.
    let result =
        history.iter().rev().find(|(_, m)| m.role == Role::Assistant).map(|(_, m)| m.text()).filter(|t| !t.is_empty());
    let session = json!({
        "id": s.id, "agent": { "id": agent.id, "name": agent.name, "model": agent.model, "model_rule": model_rule },
        "kind": s.kind, "title": s.title, "status": s.status, "error": extra.0,
        "mine": created_by == Some(actor.user_id),
        "input_tokens": extra.1, "output_tokens": extra.2, "created_at": extra.3,
        "cache_read_tokens": extra.4, "cache_write_tokens": extra.5,
        // What filled the model's context on the latest request (runtime/context.rs).
        "context": extra.6,
        "result": result,
        "approvals": approvals,
        "plan": plan,
        "inbox": inbox,
        "children": children.into_iter().map(|(cid, call, agent, status, error, tokens, turns)| json!({
            "id": cid, "tool_call_id": call, "agent": agent, "status": status, "error": error, "tokens": tokens, "turns": turns,
        })).collect::<Vec<_>>(),
        "channel": channel.map(|(kind, name, service)| json!({ "kind": kind, "name": name, "service": service })),
        "agent_messages": messaged.into_iter().map(|(call, conv, agent, kind)| json!({ "tool_call_id": call, "session": conv, "agent": agent, "kind": kind })).collect::<Vec<_>>(),
        "peer": peer.map(|(pid, name)| json!({ "id": pid, "name": name })),
        "room": room.map(|(rid, name)| json!({ "id": rid, "name": name })),
        "forked_from": forked.map(|(fid, title, mid, copied)| json!({ "id": fid, "title": title, "message_id": mid, "copied_through": copied })),
        "parent": parent.map(|(pid, agent, title, limits)| json!({ "id": pid, "agent": agent, "title": title, "limits": limits })),
        "compactions": compactions.into_iter().map(|(cid, through, summary, before, after, fallback, at)| json!({
            "id": cid, "through_message_id": through, "summary": summary, "tokens_before": before,
            "tokens_after": after, "fallback": fallback, "created_at": at,
        })).collect::<Vec<_>>(),
        "tool_calls": calls.into_iter().map(|(cid, vm, ms, at)| json!({ "id": cid, "vm": vm, "duration_ms": ms, "started_at": at })).collect::<Vec<_>>(),
        "script_calls": script_calls.into_iter().map(|(parent, cid, name, input, is_error, ms)| json!({
            "parent": parent, "id": cid, "name": name, "about": runtime::policy::about(&name, &input),
            "is_error": is_error, "duration_ms": ms,
        })).collect::<Vec<_>>(),
    });
    let messages = history.into_iter().map(|(id, m)| DetailMessage { id, role: m.role, content: m.content }).collect();
    Ok(Json(Detail { session, messages }))
}

#[derive(Deserialize)]
pub struct SendBody {
    text: String,
    /// Optional images: [{ media_type, data(base64) }]
    #[serde(default)]
    images: Vec<ImageIn>,
    /// Files uploaded to this session with `POST /api/sessions/{id}/attachments`.
    #[serde(default)]
    attachments: Vec<Uuid>,
    /// While a run is going: stop its current step for this message instead of
    /// waiting for the step to finish.
    #[serde(default)]
    interrupt: bool,
    /// The message it answers: in this session, or in an earlier session of the same
    /// conversation with the agent.
    #[serde(default)]
    reply_to: Option<i64>,
    /// The language of the app the person writes in (`ko-KR`, `en-US`): what the agent
    /// greets them in after `/new`. Else the request's Accept-Language.
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Deserialize)]
pub struct ImageIn {
    media_type: String,
    data: String,
    /// The picture's file name, if it had one; else it is named after when it came.
    #[serde(default)]
    name: Option<String>,
}

pub async fn send(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    Json(b): Json<SendBody>,
) -> ApiResult<Json<Value>> {
    let (s, agent, _) = load(&st, &actor, id).await?;
    if b.text.trim().is_empty() && b.images.is_empty() && b.attachments.is_empty() {
        return Err(bad("message is empty"));
    }
    if let Some(why) = not_for_people(&s.kind) {
        return Err(bad(why));
    }
    // `/new` starts the next session of the conversation; the agent starts without the
    // earlier context. A session nobody wrote in yet is already new.
    if b.text.trim() == "/new" && b.images.is_empty() && b.attachments.is_empty() && b.reply_to.is_none() {
        let empty: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM messages WHERE session_id = $1)")
            .bind(id)
            .fetch_one(&st.db)
            .await?;
        let next = if empty && matches!(s.kind.as_str(), "chat" | "api") {
            id
        } else {
            super::chat::new_session(&st, &actor, &agent).await?
        };
        // The agent opens the new session by greeting the person.
        let lang = match b.lang.as_deref() {
            Some(l) if l.to_lowercase().starts_with("ko") => crate::mail::Lang::Ko,
            Some(l) if !l.trim().is_empty() => crate::mail::Lang::En,
            _ => crate::mail::lang(&headers),
        };
        let greet = super::chat::session_start(lang);
        runtime::submit(&st, next, vec![ContentBlock::Text { text: greet }]).await?;
        return Ok(Json(json!({ "ok": true, "status": "new", "session": next })));
    }
    let files = super::attachments::blocks(&st, id, agent.id, &b.attachments).await?;
    let mut content: Vec<ContentBlock> = Vec::new();
    if let Some(mid) = b.reply_to {
        content.push(ContentBlock::Text { text: super::chat::reply_to(&st, &actor, id, &agent, mid).await? });
    }
    // Pictures are kept on the agent's main computer too, under ~/Downloads, and the
    // agent opens them with its tools.
    let images: Vec<super::attachments::InlineImage> = b
        .images
        .into_iter()
        .filter(|i| ["image/png", "image/jpeg", "image/gif", "image/webp"].contains(&i.media_type.as_str()))
        .map(|i| super::attachments::InlineImage { media_type: i.media_type, data: i.data, name: i.name })
        .collect();
    content.extend(super::attachments::save_images(&st, id, s.org_id, Some(actor.user_id), agent.id, images).await?);
    content.extend(files);
    if !b.text.trim().is_empty() {
        content.push(ContentBlock::Text { text: crate::api::chat::unframed(b.text) });
    }
    let status = deliver(&st, &actor, id, &s.status, content, b.interrupt).await?;
    Ok(Json(json!({ "ok": true, "status": status })))
}

/// Hands a person's message to a session: read at the run's next step while one is
/// going (or now, with `interrupt`), else it starts the next run. Replying while
/// calls wait for approval denies them. Says which: "steering" or "queued".
pub(crate) async fn deliver(
    st: &AppState,
    actor: &Actor,
    id: Uuid,
    status: &str,
    content: Vec<ContentBlock>,
    interrupt: bool,
) -> ApiResult<&'static str> {
    if status == "running" || status == "queued" {
        // Steering: the run reads it at its next step, or now when it interrupts.
        runtime::steer::queue(st, id, &content, interrupt, Some(actor.user_id)).await?;
        // The run may have ended in the meantime; then the message starts the next one.
        let now: String =
            sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1").bind(id).fetch_one(&st.db).await?;
        if !["running", "queued", "waiting"].contains(&now.as_str()) {
            runtime::steer::deliver_leftover(st, id).await?;
        }
        return Ok("steering");
    }
    if status == "waiting" {
        // Replying instead of deciding denies what waits; the agent sees the reply next.
        runtime::approvals::deny_pending(st, id, Some(actor.user_id), "The user replied instead of approving.").await?;
    }
    runtime::submit(st, id, content).await?;
    Ok("queued")
}

/// Stop the current step for the messages waiting to be read.
pub async fn interrupt(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    let done = runtime::steer::interrupt(&st, id).await?;
    Ok(Json(json!({ "ok": done })))
}

pub async fn cancel(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    runtime::stop(&st, id, Some(actor.user_id)).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (s, agent, created_by) = load(&st, &actor, id).await?;
    let acc = crate::rbac::org_access(&st.db, &actor, s.org_id).await?;
    if created_by != Some(actor.user_id) && !acc.can_manage(agent.team_id, agent.created_by) {
        return Err(crate::error::forbidden());
    }
    st.runtime.cancel(id);
    runtime::delegate::stop_all(&st, id).await;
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
    Ok(ws.protocols([crate::auth::WS_PROTOCOL]).on_upgrade(move |socket| pump(st, socket, id, s.status)))
}

async fn pump(st: AppState, mut ws: WebSocket, id: Uuid, status: String) {
    let mut rx = st.runtime.subscribe(id);
    let now = [Some(json!({ "type": "status", "status": status })), st.runtime.waiting(id)];
    for ev in now.into_iter().flatten() {
        if ws.send(Message::Text(ev.to_string().into())).await.is_err() {
            return;
        }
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

#[derive(Deserialize)]
pub struct ForkBody {
    /// The last message to keep; the whole session when left out.
    message_id: Option<i64>,
}

/// A new chat with the agent that starts with this session's messages up to one of
/// them. Nothing runs until the user writes.
pub async fn fork(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ForkBody>,
) -> ApiResult<Json<Value>> {
    use gx_llm::{Message, Role};
    let (s, agent, _) = load(&st, &actor, id).await?;
    if s.kind == "delegate" {
        return Err(bad("a subagent's session cannot be forked; fork the session that started it"));
    }
    let history = runtime::load_history(&st, id).await?;
    let cut = match b.message_id {
        Some(m) => {
            history.iter().position(|(mid, _)| *mid == m).ok_or_else(|| bad("no such message in this session"))?
        }
        None => history.len().checked_sub(1).ok_or_else(|| bad("the session has no messages yet"))?,
    };
    let mut keep: Vec<(i64, Message)> = history[..=cut].to_vec();
    // A fork that ends on tool calls keeps their results, without what was said with them.
    if keep.last().is_some_and(|(_, m)| {
        m.role == Role::Assistant && m.content.iter().any(|c| matches!(c, ContentBlock::ToolUse { .. }))
    }) {
        if let Some((nid, next)) = history.get(cut + 1) {
            let results: Vec<ContentBlock> =
                next.content.iter().filter(|c| matches!(c, ContentBlock::ToolResult { .. })).cloned().collect();
            if !results.is_empty() {
                keep.push((*nid, Message { role: Role::User, content: results }));
            }
        }
    }
    let through = keep.last().map(|(mid, _)| *mid);
    let calls: Vec<String> = keep
        .iter()
        .flat_map(|(_, m)| m.content.iter())
        .filter_map(|c| match c {
            ContentBlock::ToolUse { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    let fid = Uuid::new_v4();
    let kind = if actor.key.is_some() { "api" } else { "chat" };
    let title = if s.title.is_empty() { String::new() } else { format!("{} (fork)", s.title) };
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO sessions (id, agent_id, org_id, kind, title, created_by, forked_from_session_id, forked_from_message_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(fid)
    .bind(agent.id)
    .bind(s.org_id)
    .bind(kind)
    .bind(&title)
    .bind(actor.user_id)
    .bind(id)
    .bind(through)
    .execute(&mut *tx)
    .await?;
    let mut ids = std::collections::HashMap::new();
    for (mid, m) in &keep {
        let new: i64 = sqlx::query_scalar(
            "INSERT INTO messages (session_id, role, content, recall)
                 VALUES ($1, $2, $3, (SELECT recall FROM messages WHERE id = $4)) RETURNING id",
        )
        .bind(fid)
        .bind(if m.role == Role::User { "user" } else { "assistant" })
        .bind(serde_json::to_value(&m.content).map_err(|e| AppError::Internal(e.into()))?)
        .bind(mid)
        .fetch_one(&mut *tx)
        .await?;
        ids.insert(*mid, new);
    }
    sqlx::query(
        "INSERT INTO tool_calls (id, session_id, vm_id, name, input, output, is_error, started_at, duration_ms, parent_id)
         SELECT id, $2, vm_id, name, input, output, is_error, started_at, duration_ms, parent_id FROM tool_calls
         WHERE session_id = $1 AND (id = ANY($3) OR parent_id = ANY($3))",
    )
    .bind(id)
    .bind(fid)
    .bind(&calls)
    .execute(&mut *tx)
    .await?;
    // Summaries of the kept part still stand in for what they summarized.
    let compactions: Vec<(i64, String, i64, i64, bool)> = sqlx::query_as(
        "SELECT through_message_id, summary, tokens_before, tokens_after, fallback FROM session_compactions
         WHERE session_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    for (t, summary, before, after, fallback) in compactions {
        let Some(new) = ids.get(&t) else { continue };
        sqlx::query(
            "INSERT INTO session_compactions (session_id, through_message_id, summary, tokens_before, tokens_after, fallback)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(fid)
        .bind(new)
        .bind(summary)
        .bind(before)
        .bind(after)
        .bind(fallback)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": fid, "kind": kind, "messages": keep.len() })))
}
