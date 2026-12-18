//! `message_agent`: one agent writes to another and waits for its answer. Unlike a
//! subagent (`delegate_task`), the agent written to is itself, with its own tools,
//! computers and memory, and the two keep one conversation (a session of kind
//! `agent`, owned by the agent written to) that goes on from call to call until the
//! writer starts over.
//!
//! An agent answering in such a conversation that writes to an agent waiting for it
//! (the writer, or one further up when agents wrote on: A → B → C → A) does not
//! start a conversation with it: its message goes back up as the answer, and the
//! waiting agent goes on from there (and may write again). Agents may write to
//! others, through their own conversations, up to [`MAX_DEPTH`] calls deep; a
//! conversation answers one message at a time.
use super::tools::AgentRow;
use crate::state::AppState;
use gx_llm::{Message, ToolSpec};
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// How deep agents may write to each other: A → B → C → D.
pub const MAX_DEPTH: usize = 3;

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

pub fn spec(targets: &[(Uuid, String, String)]) -> ToolSpec {
    let list: Vec<String> = targets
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
    ToolSpec {
        name: "message_agent".into(),
        description: format!(
            "Write to another agent and wait for its answer: ask a colleague that knows or can do something you cannot. It works with its own tools, computers and memory, and remembers what the two of you said before; set new_conversation to start over. Say who you are working for and what you need back. Writing to an agent that is waiting for your answer (the one that wrote to you, or one that wrote to it) answers it in the conversation it waits on, and ends your turn. Agents you may write to: {}.",
            list.join("; ")
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "agent": { "type": "string", "description": "Name of the agent to write to." },
                "message": { "type": "string", "description": "What to say or ask." },
                "new_conversation": { "type": "boolean", "description": "Forget the earlier conversation with this agent and start a new one." }
            },
            "required": ["agent", "message"],
            "additionalProperties": false
        }),
    }
}

fn out(text: String, is_error: bool) -> VmOutput {
    VmOutput { text, images: vec![], is_error, data: None }
}

/// Removes the conversation's depth mark when its run is over.
struct Mark<'a>(&'a AppState, Uuid);

impl Drop for Mark<'_> {
    fn drop(&mut self) {
        self.0.runtime.depth.lock().expect("lock").remove(&self.1);
    }
}

/// Writing to an agent that waits, up the chain of conversations this one answers,
/// for an answer: the message goes back to it as the answer of each conversation in
/// between, and their turns end (see `answered_back` in the runtime), instead of
/// opening a new conversation with it while it waits. Some(None) when it waits on
/// this conversation, Some(Some(name)) through the agent named, None when it does not
/// wait.
async fn answer_up(
    st: &AppState,
    me: &AgentRow,
    to: Uuid,
    to_name: &str,
    parent: Uuid,
    message: &str,
) -> Result<Option<Option<String>>, String> {
    // The conversations from this one up, while each is answering a call.
    let mut chain = vec![];
    let mut cur = parent;
    loop {
        let Some((_, waiting)) = st.runtime.depth.lock().expect("lock").get(&cur).copied() else { break };
        let writer: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT a.id, a.name FROM agent_conversations c JOIN agents a ON a.id = c.from_agent WHERE c.session_id = $1",
        )
        .bind(cur)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| e.to_string())?;
        let Some((writer, writer_name)) = writer else { break };
        chain.push((cur, writer_name));
        if writer == to {
            // The agent it waits on: the writer of the conversation below its own.
            let via = chain.len().checked_sub(2).map(|i| chain[i].1.clone());
            let mut g = st.runtime.replies.lock().expect("lock");
            for (i, (session, _)) in chain.iter().enumerate() {
                let text =
                    if i == 0 { message.to_string() } else { format!("{} writes to {to_name}:\n\n{message}", me.name) };
                let r = g.entry(*session).or_default();
                if !r.is_empty() {
                    r.push_str("\n\n");
                }
                r.push_str(&text);
            }
            return Ok(Some(via));
        }
        cur = waiting;
    }
    Ok(None)
}

/// The conversation session from `from` to `to`, made the first time (or anew).
async fn conversation(st: &AppState, from: &AgentRow, to: Uuid, parent: Uuid, fresh: bool) -> Result<Uuid, String> {
    let e = |e: sqlx::Error| e.to_string();
    if fresh {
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

pub async fn run(
    st: &AppState,
    agent: &AgentRow,
    targets: &[(Uuid, String, String)],
    parent: Uuid,
    call_id: &str,
    args: &Value,
) -> Result<VmOutput, String> {
    let want = args.get("agent").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let message = args.get("message").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if message.is_empty() {
        return Err("message is required".into());
    }
    let (to, to_name, _) = targets.iter().find(|(_, n, _)| n.eq_ignore_ascii_case(want)).cloned().ok_or_else(|| {
        format!(
            "you may not write to {want:?}; you may write to: {}",
            targets.iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(", ")
        )
    })?;
    if let Some(through) = answer_up(st, agent, to, &to_name, parent, message).await? {
        return Ok(out(
            match through {
                None => format!(
                    "Sent to {to_name} as your answer in this conversation; your turn ends here and {to_name} writes back here."
                ),
                Some(via) => format!(
                    "Sent to {to_name}, which is waiting for {via}'s answer: your message goes to it as your answer, through {via}; your turn ends here."
                ),
            },
            false,
        ));
    }
    let fresh = args.get("new_conversation").and_then(Value::as_bool).unwrap_or(false);
    let session = conversation(st, agent, to, parent, fresh).await?;
    let depth = {
        let mut g = st.runtime.depth.lock().expect("lock");
        let depth = g.get(&parent).map_or(0, |d| d.0) + 1;
        if depth > MAX_DEPTH {
            return Err(format!(
                "agents are already {MAX_DEPTH} messages deep in writing to each other; answer with what you have instead"
            ));
        }
        if g.contains_key(&session) {
            return Err(format!(
                "{to_name} is still answering an earlier message from you; wait for that answer first"
            ));
        }
        g.insert(session, (depth, parent));
        depth
    };
    let _mark = Mark(st, session);
    tracing::debug!(%session, depth, "message_agent");
    let _ = sqlx::query(
        "INSERT INTO agent_message_calls (session_id, tool_call_id, conversation_id, to_agent, to_agent_name)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
    )
    .bind(parent)
    .bind(call_id)
    .bind(session)
    .bind(to)
    .bind(&to_name)
    .execute(&st.db)
    .await;
    let before = super::save_message(st, session, &Message::user_text(message)).await.map_err(|e| e.to_string())?;
    st.runtime.emit(parent, json!({ "type": "agent_message", "id": call_id, "session": session, "agent": to_name }));

    // Stopping the writer stops the answer too.
    let parent_token = st.runtime.cancels.lock().expect("lock").get(&parent).cloned();
    let cancel = parent_token.map(|t| t.child_token()).unwrap_or_else(CancellationToken::new);
    st.runtime.cancels.lock().expect("lock").insert(session, cancel.clone());
    // Spawned so the conversation's run is finished properly even when this call is
    // dropped (cancelled).
    let res = tokio::spawn(super::run_child(st.clone(), session, cancel)).await.map_err(|e| e.to_string())?;

    let history = super::load_history(st, session).await.map_err(|e| e.to_string())?;
    let reply: Vec<String> = history
        .iter()
        .filter(|(id, m)| *id > before && m.role == gx_llm::Role::Assistant)
        .map(|(_, m)| m.text().trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let reply = reply.last().cloned().unwrap_or_default();
    Ok(match res {
        Ok(()) if !reply.is_empty() => out(format!("{to_name} answered:\n\n{reply}"), false),
        Ok(()) => out(format!("{to_name} finished without an answer."), false),
        Err(e) => out(
            format!(
                "{to_name} stopped before answering: {e}.{}",
                if reply.is_empty() { String::new() } else { format!("\n\nWhat it said last:\n{reply}") }
            ),
            true,
        ),
    })
}
