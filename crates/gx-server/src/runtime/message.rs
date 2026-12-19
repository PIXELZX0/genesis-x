//! `message`: the agent writes to someone, now, without ending its turn.
//!
//! - With no `to`, to whoever it talks with in this session: the person in a chat
//!   (who sees the call as a message), the channel thread or chat room the session
//!   belongs to, or the agent that wrote to it.
//! - To another agent, by name. The two keep one conversation (a session of kind
//!   `agent`, owned by the agent written to) that goes on from message to message.
//!   The writer does not wait: when the other agent's run ends, its reply comes back
//!   to the session it was written from as a new message from it
//!   (`<agent_message …>`), which starts the writer's next turn there.
//! - To another of the agent's own sessions active in the last day (`action: list`
//!   shows them): the message goes to the person or chat there as the agent's own
//!   (`<sent_from …>` in front of it), and no run starts.
//!
//! Agents writing back and forth stop starting each other's runs after [`MAX_HOPS`]
//! messages without a person in between; their messages still arrive.
use super::tools::AgentRow;
use crate::state::AppState;
use gx_llm::{ContentBlock, Message, Role, ToolSpec};
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

pub const TOOL: &str = "message";
/// Messages between agents in a row, without a person writing, after which they no
/// longer start each other's runs.
pub const MAX_HOPS: i64 = 12;
/// How recently a session must have been written in to be written to.
const ACTIVE_HOURS: i64 = 24;
/// Sessions `action: list` shows at most.
const LIST_MAX: i64 = 30;
/// Session kinds someone reads, which a message can go to.
const READ_KINDS: &[&str] = &["chat", "api", "channel", "room"];

/// The agents this one may write to: (id, name, description).
pub async fn targets(st: &AppState, agent: &AgentRow) -> Vec<(Uuid, String, String)> {
    let Some(m) = agent.harness().messaging else { return vec![] };
    if m.agents.is_empty() {
        return vec![];
    }
    sqlx::query_as(
        "SELECT id, name, description FROM agents WHERE org_id = $1 AND id = ANY($2) AND id <> $3 ORDER BY name",
    )
    .bind(agent.org_id)
    .bind(&m.agents)
    .bind(agent.id)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default()
}

/// Who the agent talks with in a session of this kind, for the tool's description.
fn partner(kind: &str) -> Option<&'static str> {
    match kind {
        "chat" | "api" => Some("the person in this chat"),
        "channel" => Some("the chat app thread this session belongs to"),
        "room" => Some("the chat room this session belongs to, as your message there"),
        "agent" => Some("the agent that wrote to you"),
        _ => None,
    }
}

pub fn spec(kind: &str, peers: &[(Uuid, String, String)]) -> ToolSpec {
    let mut d = String::from(
        "Send a message now and keep working: your turn does not end, and your final reply still goes out as usual. ",
    );
    match partner(kind) {
        Some(p) => d.push_str(&format!(
            "Without `to` it goes to {p}: use it to say what you are doing during long work, or to share something before you finish. "
        )),
        None => d.push_str("Nobody reads this session as it runs, so give `to`. "),
    }
    d.push_str(&format!(
        "`to` can name another of your sessions active in the last {ACTIVE_HOURS} hours, by the id `action: list` shows: the message goes to the person or chat there as yours, without starting a run there (for example to tell someone in their chat that a scheduled job found something)."
    ));
    if !peers.is_empty() {
        let list: Vec<String> = peers
            .iter()
            .map(|(_, n, d)| {
                let d = d.split_whitespace().collect::<Vec<_>>().join(" ");
                if d.is_empty() {
                    n.clone()
                } else {
                    format!("{n} ({})", d.chars().take(160).collect::<String>())
                }
            })
            .collect();
        d.push_str(&format!(
            " `to` can also name another agent, to ask a colleague that knows or can do something you cannot. It works with its own tools, computers and memory, and remembers what the two of you said before; set new_conversation to start over. Say who you are working for and what you need back. You do not wait for it: its answer comes to this session later as a new message from it, and you go on from there. Agents you may write to: {}.",
            list.join("; ")
        ));
    }
    let mut props = json!({
        "action": { "type": "string", "enum": ["send", "list"], "description": "send (the default) or list: your other sessions you can write to." },
        "to": { "type": "string", "description": if peers.is_empty() { "A session id from action list. Omit to write to whoever you talk with here." } else { "An agent's name, or a session id from action list. Omit to write to whoever you talk with here." } },
        "text": { "type": "string", "description": "The message, in Markdown." },
    });
    if !peers.is_empty() {
        props["new_conversation"] = json!({ "type": "boolean", "description": "With an agent: forget the earlier conversation with it and start a new one." });
    }
    ToolSpec {
        name: TOOL.into(),
        description: d,
        input_schema: json!({ "type": "object", "properties": props, "additionalProperties": false }),
    }
}

fn out(text: String) -> VmOutput {
    VmOutput { text, images: vec![], is_error: false, data: None }
}

fn attr(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' => '\'',
            '<' | '>' | '\n' | '\r' => ' ',
            c => c,
        })
        .collect()
}

/// The text block in front of a message from another agent.
pub(crate) fn agent_header(from: &str, conversation: Uuid, hops: i64) -> String {
    format!("<agent_message from=\"{}\" conversation=\"{conversation}\" hops=\"{hops}\">", attr(from))
}

/// The text block in front of what the agent sent to this session from another.
pub(crate) fn sent_header(session: Uuid, kind: &str, title: &str) -> String {
    format!("<sent_from session=\"{session}\" kind=\"{}\" title=\"{}\">", attr(kind), attr(title))
}

/// Whether an assistant message is one the agent sent here from another session, which
/// was posted where the session's replies go when it was sent.
pub(crate) fn is_sent(m: &Message) -> bool {
    m.role == Role::Assistant
        && m.content.iter().any(|b| matches!(b, ContentBlock::Text { text } if text.starts_with("<sent_from ")))
}

fn hops_attr(text: &str) -> Option<i64> {
    let rest = text.strip_prefix("<agent_message ")?;
    let at = rest.find("hops=\"")? + 6;
    rest[at..].split('"').next()?.parse().ok()
}

/// How many messages between agents led to the latest message in the history: 0 when
/// a person wrote it.
pub(crate) fn hops_of(history: &[(i64, Message)]) -> i64 {
    let last = history.iter().rev().map(|(_, m)| m).find(|m| {
        m.role == Role::User
            && m.content.iter().any(|b| matches!(b, ContentBlock::Text { .. } | ContentBlock::File { .. }))
    });
    last.map(|m| {
        m.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => hops_attr(text),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    })
    .unwrap_or(0)
}

/// What the agent said in its final reply after message `after`: its last text.
fn final_reply(history: &[(i64, Message)], after: i64) -> String {
    history
        .iter()
        .filter(|(id, m)| *id > after && m.role == Role::Assistant && !is_sent(m))
        .map(|(_, m)| m.text().trim().to_string())
        .filter(|t| !t.is_empty())
        .last()
        .unwrap_or_default()
}

/// Hands a message to a session as a user message: read at the run's next step while
/// one goes, else it starts the next run (`run`) or only joins the conversation.
async fn deliver(st: &AppState, session: Uuid, content: Vec<ContentBlock>, run: bool) -> Result<(), String> {
    let e = |e: anyhow::Error| e.to_string();
    let status: String = sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1")
        .bind(session)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the session it goes to is gone")?;
    if ["running", "queued", "waiting"].contains(&status.as_str()) {
        // What a waiting run reads once it goes on; a person's approval is not denied.
        super::steer::queue(st, session, &content, false, None).await.map_err(e)?;
        let now: String = sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1")
            .bind(session)
            .fetch_one(&st.db)
            .await
            .map_err(|e| e.to_string())?;
        if !["running", "queued", "waiting"].contains(&now.as_str()) {
            super::steer::deliver_leftover(st, session).await.map_err(e)?;
        }
    } else if run {
        super::submit(st, session, content).await.map_err(|e| format!("{e:?}"))?;
    } else {
        super::save_message(st, session, &Message { role: Role::User, content }).await.map_err(e)?;
    }
    Ok(())
}

/// Keeps a message the agent sent from elsewhere in a session's history: now when the
/// session is not running, else when its run ends ([`flush`]), so it never lands
/// between a tool call and its result.
async fn keep(st: &AppState, session: Uuid, content: Vec<ContentBlock>) -> Result<(), String> {
    let e = |e: sqlx::Error| e.to_string();
    let status: String = sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1")
        .bind(session)
        .fetch_one(&st.db)
        .await
        .map_err(e)?;
    if ["running", "queued", "waiting"].contains(&status.as_str()) {
        sqlx::query("INSERT INTO session_outbox (session_id, content) VALUES ($1, $2)")
            .bind(session)
            .bind(super::pg_json(&content).map_err(|e| e.to_string())?)
            .execute(&st.db)
            .await
            .map_err(e)?;
        st.runtime.emit(session, json!({ "type": "sent_here", "content": content }));
    } else {
        super::save_message(st, session, &Message { role: Role::Assistant, content })
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// After a run: the messages sent to the session while it ran join its history.
pub(crate) async fn flush(st: &AppState, session: Uuid) {
    let rows: Vec<(i64, Value)> =
        match sqlx::query_as("DELETE FROM session_outbox WHERE session_id = $1 RETURNING id, content")
            .bind(session)
            .fetch_all(&st.db)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(%session, "taking messages sent to the session: {e}");
                return;
            }
        };
    let mut rows = rows;
    rows.sort_by_key(|r| r.0);
    for (_, v) in rows {
        let Ok(content) = serde_json::from_value::<Vec<ContentBlock>>(v) else { continue };
        if let Err(e) = super::save_message(st, session, &Message { role: Role::Assistant, content }).await {
            tracing::warn!(%session, "keeping a message sent to the session: {e:#}");
        }
    }
}

/// Posts text where a session's replies go outside Genesis X: its channel thread or
/// chat room. False when it has neither.
async fn post_out(st: &AppState, session: Uuid, agent: &AgentRow, text: &str) -> Result<bool, String> {
    if crate::channels::post_to_session(st, session, text).await {
        return Ok(true);
    }
    super::rooms::post_as_agent(st, session, agent.id, &agent.name, text).await.map_err(|e| format!("{e:#}"))
}

/// The conversation this session is, when another agent wrote to the agent in it:
/// (writer, writer's name, where answers go).
async fn writer_of(st: &AppState, session: Uuid) -> Result<Option<(Uuid, String, Option<Uuid>)>, String> {
    sqlx::query_as(
        "SELECT a.id, a.name, c.reply_session FROM agent_conversations c JOIN agents a ON a.id = c.from_agent
          WHERE c.session_id = $1",
    )
    .bind(session)
    .fetch_optional(&st.db)
    .await
    .map_err(|e| e.to_string())
}

/// The conversation session from `from` to `to`, made the first time (or anew).
async fn conversation(st: &AppState, from: &AgentRow, to: Uuid, parent: Uuid, fresh: bool) -> Result<Uuid, String> {
    let e = |e: sqlx::Error| e.to_string();
    if fresh {
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM agent_conversations c JOIN sessions s ON s.id = c.session_id
                WHERE c.from_agent = $1 AND c.to_agent = $2 AND s.status IN ('running', 'queued'))",
        )
        .bind(from.id)
        .bind(to)
        .fetch_one(&st.db)
        .await
        .map_err(e)?;
        if busy {
            return Err(
                "it is still answering your last message; write without new_conversation, or wait for its answer"
                    .into(),
            );
        }
        sqlx::query("DELETE FROM agent_conversations WHERE from_agent = $1 AND to_agent = $2")
            .bind(from.id)
            .bind(to)
            .execute(&st.db)
            .await
            .map_err(e)?;
    }
    let have: Option<Uuid> =
        sqlx::query_scalar("SELECT session_id FROM agent_conversations WHERE from_agent = $1 AND to_agent = $2")
            .bind(from.id)
            .bind(to)
            .fetch_optional(&st.db)
            .await
            .map_err(e)?;
    if let Some(s) = have {
        return Ok(s);
    }
    let sid = Uuid::new_v4();
    let mut tx = st.db.begin().await.map_err(e)?;
    sqlx::query(
        "INSERT INTO sessions (id, agent_id, org_id, kind, title, created_by)
         SELECT $1, $2, org_id, 'agent', $3, created_by FROM sessions WHERE id = $4",
    )
    .bind(sid)
    .bind(to)
    .bind(from.name.chars().take(80).collect::<String>())
    .bind(parent)
    .execute(&mut *tx)
    .await
    .map_err(e)?;
    let n = sqlx::query(
        "INSERT INTO agent_conversations (from_agent, to_agent, session_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(from.id)
    .bind(to)
    .bind(sid)
    .execute(&mut *tx)
    .await
    .map_err(e)?
    .rows_affected();
    if n == 0 {
        // Another call made it first.
        tx.rollback().await.map_err(e)?;
        return sqlx::query_scalar(
            "SELECT session_id FROM agent_conversations WHERE from_agent = $1 AND to_agent = $2",
        )
        .bind(from.id)
        .bind(to)
        .fetch_one(&st.db)
        .await
        .map_err(e);
    }
    tx.commit().await.map_err(e)?;
    Ok(sid)
}

/// One of the agent's sessions a message can go to.
#[derive(sqlx::FromRow)]
struct Target {
    id: Uuid,
    kind: String,
    title: String,
    status: String,
    person: Option<String>,
    place: Option<String>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

impl Target {
    fn label(&self) -> String {
        let t = self.title.trim();
        let t = if t.is_empty() { "untitled" } else { t };
        match (&self.place, &self.person) {
            (Some(p), _) => format!("{t} ({p})"),
            (None, Some(u)) => format!("{t} ({u})"),
            _ => t.to_string(),
        }
    }
}

async fn active(st: &AppState, agent: &AgentRow, me: Uuid, id: Option<&str>) -> Result<Vec<Target>, String> {
    sqlx::query_as(
        "SELECT s.id, s.kind, s.title, s.status, u.name AS person,
                COALESCE((SELECT c.name FROM channel_threads t JOIN agent_channels c ON c.id = t.channel_id WHERE t.session_id = s.id LIMIT 1),
                         (SELECT COALESCE(NULLIF(r.name, ''), 'chat room') FROM room_agents ra JOIN rooms r ON r.id = ra.room_id WHERE ra.session_id = s.id LIMIT 1)) AS place,
                s.updated_at
           FROM sessions s LEFT JOIN users u ON u.id = s.created_by
          WHERE s.agent_id = $1 AND s.org_id = $2 AND s.id <> $3 AND s.kind = ANY($4)
            AND s.parent_session_id IS NULL AND s.updated_at > now() - make_interval(hours => $5::int)
            AND ($6::text IS NULL OR s.id::text LIKE $6 || '%')
          ORDER BY s.updated_at DESC LIMIT $7",
    )
    .bind(agent.id)
    .bind(agent.org_id)
    .bind(me)
    .bind(READ_KINDS.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    .bind(ACTIVE_HOURS as i32)
    .bind(id.map(str::to_lowercase))
    .bind(LIST_MAX)
    .fetch_all(&st.db)
    .await
    .map_err(|e| e.to_string())
}

fn list_text(ts: &[Target]) -> String {
    if ts.is_empty() {
        return format!("You have no other session active in the last {ACTIVE_HOURS} hours that someone reads.");
    }
    let mut s =
        format!("Your other sessions active in the last {ACTIVE_HOURS} hours, latest first (id · kind · title):\n");
    for t in ts {
        let ago = (chrono::Utc::now() - t.updated_at).num_minutes();
        let ago = if ago < 60 { format!("{ago} min ago") } else { format!("{} h ago", ago / 60) };
        s.push_str(&format!(
            "- {} · {} · {} · {ago}{}\n",
            &t.id.to_string()[..8],
            t.kind,
            t.label(),
            if t.status == "running" { " · running now" } else { "" }
        ));
    }
    s.push_str("Pass the id as `to`.");
    s
}

/// The session the tool call runs in, and the agent's view of it.
pub struct Here<'a> {
    pub st: &'a AppState,
    pub agent: &'a AgentRow,
    pub session: Uuid,
    pub kind: &'a str,
    pub peers: &'a [(Uuid, String, String)],
}

pub async fn run(h: Here<'_>, call_id: &str, args: &Value) -> Result<VmOutput, String> {
    let st = h.st;
    let to = args.get("to").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    if args.get("action").and_then(Value::as_str) == Some("list") {
        return Ok(out(list_text(&active(st, h.agent, h.session, None).await?)));
    }
    let text = args.get("text").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if text.is_empty() {
        return Err("text is required".into());
    }
    let history = super::load_history(st, h.session).await.map_err(|e| e.to_string())?;
    let hops = hops_of(&history) + 1;
    let writer = if h.kind == "agent" { writer_of(st, h.session).await? } else { None };

    // To whoever the agent talks with here.
    let to_writer = writer.as_ref().filter(|w| to.is_some_and(|t| t.eq_ignore_ascii_case(&w.1)));
    if to.is_none() || to_writer.is_some() {
        if let Some((_, name, reply)) = &writer {
            let Some(reply) = reply else {
                return Err(format!("{name} wrote to you from a conversation that is gone; your reply stays here"));
            };
            let content = vec![
                ContentBlock::Text { text: agent_header(&h.agent.name, h.session, hops) },
                ContentBlock::Text { text: text.to_string() },
            ];
            deliver(st, *reply, content, hops <= MAX_HOPS).await?;
            return Ok(out(format!("Sent to {name}. Keep working; your final reply goes to it too.")));
        }
        return match h.kind {
            "chat" | "api" => {
                Ok(out("Sent: the person sees it now. Keep working; your final reply goes to them as usual.".into()))
            }
            "channel" | "room" => {
                if post_out(st, h.session, h.agent, text).await? {
                    Ok(out("Posted. Keep working; your final reply is posted as usual.".into()))
                } else {
                    Err("this session's chat is gone; nothing was sent".into())
                }
            }
            k => Err(format!(
                "nobody reads this {k} session as it runs; give `to`: one of your sessions from action list{}",
                if h.peers.is_empty() { "" } else { ", or an agent" }
            )),
        };
    }
    let to = to.unwrap_or_default();

    // To another agent.
    if let Some((aid, name, _)) = h.peers.iter().find(|(_, n, _)| n.eq_ignore_ascii_case(to)).cloned() {
        if hops > MAX_HOPS {
            return Err(format!(
                "agents have written to each other {MAX_HOPS} times in a row without a person; answer with what you have instead"
            ));
        }
        let fresh = args.get("new_conversation").and_then(Value::as_bool).unwrap_or(false);
        let conv = conversation(st, h.agent, aid, h.session, fresh).await?;
        sqlx::query("UPDATE agent_conversations SET reply_session = $2, hops = $3 WHERE session_id = $1")
            .bind(conv)
            .bind(h.session)
            .bind(hops as i32)
            .execute(&st.db)
            .await
            .map_err(|e| e.to_string())?;
        record(st, h.session, call_id, conv, Some(aid), &name, "agent").await;
        let content = vec![
            ContentBlock::Text { text: agent_header(&h.agent.name, conv, hops) },
            ContentBlock::Text { text: text.to_string() },
        ];
        deliver(st, conv, content, true).await?;
        st.runtime.emit(
            h.session,
            json!({ "type": "agent_message", "id": call_id, "session": conv, "agent": name, "kind": "agent" }),
        );
        return Ok(out(format!(
            "Sent to {name}. You do not wait for it: its answer comes to this conversation as a new message from {name}. Go on with what you can do meanwhile, or end your turn."
        )));
    }

    // To another of its sessions.
    let hex: String = to.chars().filter(|c| *c != '-').collect();
    let looks_like_id = hex.len() >= 8 && hex.chars().all(|c| c.is_ascii_hexdigit());
    if !looks_like_id {
        let mut known: Vec<String> = h.peers.iter().map(|p| p.1.clone()).collect();
        if let Some(w) = &writer {
            known.insert(0, w.1.clone());
        }
        return Err(if known.is_empty() {
            format!("{to:?} is not a session id; list your sessions with action list")
        } else {
            format!(
                "you may not write to {to:?}; agents you may write to: {}, or a session id from action list",
                known.join(", ")
            )
        });
    }
    let found = active(st, h.agent, h.session, Some(&to.to_lowercase())).await?;
    let t = match found.as_slice() {
        [t] => t,
        [] => {
            return Err(format!(
                "no session of yours starting with {to} was active in the last {ACTIVE_HOURS} hours; list them with action list"
            ))
        }
        _ => return Err(format!("{to} matches more than one session; give more of the id")),
    };
    let here: (String, String) = sqlx::query_as("SELECT kind, title FROM sessions WHERE id = $1")
        .bind(h.session)
        .fetch_one(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    let content = vec![
        ContentBlock::Text { text: sent_header(h.session, &here.0, &here.1) },
        ContentBlock::Text { text: text.to_string() },
    ];
    if t.kind == "channel" || t.kind == "room" {
        if !post_out(st, t.id, h.agent, text).await? {
            return Err("that session's chat is gone; nothing was sent".into());
        }
    }
    keep(st, t.id, content).await?;
    record(st, h.session, call_id, t.id, None, &t.label(), "session").await;
    st.runtime.emit(
        h.session,
        json!({ "type": "agent_message", "id": call_id, "session": t.id, "agent": t.label(), "kind": "session" }),
    );
    Ok(out(format!(
        "Sent to {} ({}). No run starts there; when they write back, it reaches you in that session.",
        t.label(),
        t.kind
    )))
}

/// Keeps which conversation or session a call went to, for the chat's link.
async fn record(st: &AppState, session: Uuid, call: &str, to: Uuid, agent: Option<Uuid>, label: &str, kind: &str) {
    let _ = sqlx::query(
        "INSERT INTO agent_message_calls (session_id, tool_call_id, conversation_id, to_agent, to_agent_name, kind)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
    )
    .bind(session)
    .bind(call)
    .bind(to)
    .bind(agent)
    .bind(label)
    .bind(kind)
    .execute(&st.db)
    .await;
}

/// When the run of a conversation another agent wrote to ends: its reply goes back to
/// the session the writer wrote from, as a new message there.
pub fn run_ended(st: &AppState, session: Uuid, status: &str, error: Option<String>) {
    let (st, status) = (st.clone(), status.to_string());
    tokio::spawn(async move {
        if let Err(e) = answer(&st, session, &status, error).await {
            tracing::warn!(%session, "answering the agent that wrote: {e}");
        }
    });
}

async fn answer(st: &AppState, session: Uuid, status: &str, error: Option<String>) -> Result<(), String> {
    if status == "waiting" {
        return Ok(());
    }
    let row: Option<(Option<Uuid>, i32, i64, String)> = sqlx::query_as(
        "SELECT c.reply_session, c.hops, c.answered_id, a.name FROM agent_conversations c JOIN agents a ON a.id = c.to_agent
          WHERE c.session_id = $1",
    )
    .bind(session)
    .fetch_optional(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    let Some((Some(reply), hops, answered, me)) = row else { return Ok(()) };
    let history = super::load_history(st, session).await.map_err(|e| e.to_string())?;
    let last = history.last().map(|(id, _)| *id).unwrap_or(answered);
    // Claimed, so two endings never send the same answer.
    let claimed =
        sqlx::query("UPDATE agent_conversations SET answered_id = $2 WHERE session_id = $1 AND answered_id = $3")
            .bind(session)
            .bind(last)
            .bind(answered)
            .execute(&st.db)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
    if claimed == 0 || last == answered {
        return Ok(());
    }
    let text = match status {
        "error" => format!("I could not answer: {}", error.unwrap_or_default()),
        _ => final_reply(&history, answered),
    };
    if text.trim().is_empty() {
        return Ok(());
    }
    let hops = (hops as i64).max(hops_of(&history)) + 1;
    let content = vec![ContentBlock::Text { text: agent_header(&me, session, hops) }, ContentBlock::Text { text }];
    deliver(st, reply, content, hops <= MAX_HOPS).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(t: &str) -> Message {
        Message { role: Role::Assistant, content: vec![ContentBlock::Text { text: t.into() }] }
    }

    fn from_agent(hops: i64, body: &str) -> Message {
        Message {
            role: Role::User,
            content: vec![
                ContentBlock::Text { text: agent_header("planner", Uuid::nil(), hops) },
                ContentBlock::Text { text: body.into() },
            ],
        }
    }

    #[test]
    fn hops_count_from_the_latest_message() {
        assert_eq!(hops_of(&[]), 0);
        let h = vec![(1, Message::user_text("hi")), (2, said("ok"))];
        assert_eq!(hops_of(&h), 0);
        let h = vec![(1, Message::user_text("hi")), (2, said("ok")), (3, from_agent(4, "done"))];
        assert_eq!(hops_of(&h), 4);
        // Tool results are not messages; a person writing starts over.
        let tr = Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult { tool_use_id: "a".into(), content: vec![], is_error: false }],
        };
        let h = vec![(3, from_agent(4, "done")), (4, said("x")), (5, tr.clone())];
        assert_eq!(hops_of(&h), 4);
        let h = vec![(3, from_agent(4, "done")), (4, said("x")), (5, tr), (6, Message::user_text("thanks"))];
        assert_eq!(hops_of(&h), 0);
        assert_eq!(hops_attr("<agent_message from=\"a \' b\" conversation=\"x\" hops=\"12\">"), Some(12));
        assert_eq!(hops_attr("hops=\"3\""), None);
    }

    #[test]
    fn headers_keep_one_line_and_quotes_out() {
        let h = agent_header("ops \"bot\"\n<x>", Uuid::nil(), 2);
        assert!(h.starts_with("<agent_message from=\"ops 'bot'  x \" ") && !h.contains('\n'), "{h}");
        assert!(crate::api::chat::is_framing(&h));
        let s = sent_header(Uuid::nil(), "schedule", "Daily \"report\"");
        assert!(s.contains("title=\"Daily 'report'\"") && crate::api::chat::is_framing(&s), "{s}");
        let sent = Message {
            role: Role::Assistant,
            content: vec![ContentBlock::Text { text: s }, ContentBlock::Text { text: "found it".into() }],
        };
        assert!(is_sent(&sent) && !is_sent(&said("found it")));
    }

    #[test]
    fn the_answer_is_the_last_thing_said_after_the_mark() {
        let sent = Message {
            role: Role::Assistant,
            content: vec![
                ContentBlock::Text { text: sent_header(Uuid::nil(), "chat", "x") },
                ContentBlock::Text { text: "elsewhere".into() },
            ],
        };
        let h = vec![
            (1, from_agent(1, "q")),
            (2, said("old")),
            (3, from_agent(3, "q2")),
            (4, said("working")),
            (5, said(" final ")),
            (6, sent),
        ];
        assert_eq!(final_reply(&h, 2), "final");
        assert_eq!(final_reply(&h, 6), "");
    }
}
