//! Agents in people's chats (`api::rooms`). Each agent in a room has one session of
//! kind `room`. When a message calls on it, the messages it has not seen yet reach it
//! as one user message (or join its run, if it is working); when its run ends, what it
//! said is posted to the room as its message.
//!
//! An agent is called on when a message mentions it (`@name`), or by every message of
//! the one person in a group chat where it is the only agent. Agents call on each other
//! the same way, by mentioning; after [`MAX_STREAK`] agent messages in a row nobody
//! else is woken until a person writes again.
use crate::{
    api::rooms::{self, Author, Room},
    state::AppState,
};
use gx_llm::{ContentBlock, Message, Role};
use serde_json::json;
use uuid::Uuid;

/// Agent messages in a row, without a person writing, after which agents stop waking
/// each other.
pub const MAX_STREAK: i64 = 12;
/// Room messages one delivery carries at most; older unseen ones are only counted.
const MAX_BATCH: i64 = 50;
/// The longest message posted to a room; longer replies are split.
const MAX_POST: usize = 10_000;

/// After a message was posted: wake the agents it calls on.
pub fn on_message(st: &AppState, room: Uuid, message: i64) {
    let st = st.clone();
    tokio::spawn(async move {
        if let Err(e) = wake(&st, room, message).await {
            tracing::warn!(%room, "waking agents in a chat: {e:#}");
        }
    });
}

/// Which of `agents` (id, name) `body` mentions as `@name`, ignoring case. A name must
/// not run on into more letters (`@ops` does not mention `@ops-bot`).
pub fn mentioned(body: &str, agents: &[(Uuid, String)]) -> Vec<Uuid> {
    let lower = body.to_lowercase();
    let mut found: Vec<(usize, Uuid)> = Vec::new();
    // Longer names first, so `@ops-bot` is not also read as `@ops`.
    let mut by_len: Vec<&(Uuid, String)> = agents.iter().collect();
    by_len.sort_by_key(|a| std::cmp::Reverse(a.1.len()));
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for (id, name) in by_len {
        let needle = format!("@{}", name.to_lowercase());
        let mut from = 0;
        while let Some(i) = lower[from..].find(&needle) {
            let start = from + i;
            let end = start + needle.len();
            let next = lower[end..].chars().next();
            let boundary = next.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'));
            let overlaps = taken.iter().any(|(s, e)| start < *e && end > *s);
            if boundary && !overlaps {
                taken.push((start, end));
                if !found.iter().any(|f| f.1 == *id) {
                    found.push((start, *id));
                }
            }
            from = end;
        }
    }
    found.sort();
    found.into_iter().map(|f| f.1).collect()
}

async fn wake(st: &AppState, room_id: Uuid, message: i64) -> anyhow::Result<()> {
    let (body, user_id, author): (String, Option<Uuid>, Option<Uuid>) =
        sqlx::query_as("SELECT body, user_id, agent_id FROM room_messages WHERE id = $1 AND kind = 'text'")
            .bind(message)
            .fetch_optional(&st.db)
            .await?
            .unwrap_or_default();
    let agents: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT a.id, a.name FROM room_agents ra JOIN agents a ON a.id = ra.agent_id WHERE ra.room_id = $1",
    )
    .bind(room_id)
    .fetch_all(&st.db)
    .await?;
    if agents.is_empty() || (user_id.is_none() && author.is_none()) {
        return Ok(());
    }
    let room = rooms::fetch(&st.db, room_id).await?;
    let mut targets = mentioned(&body, &agents);
    targets.retain(|t| Some(*t) != author);
    if author.is_none() && targets.is_empty() && agents.len() == 1 && room.kind == "group" {
        let people = rooms::people_names(&st.db, room_id).await?.len();
        if people == 1 {
            targets.push(agents[0].0);
        }
    }
    if targets.is_empty() {
        return Ok(());
    }
    if author.is_some() {
        // Agents mentioning each other stop after a while, until a person writes.
        let (streak, noted): (i64, bool) = sqlx::query_as(
            "WITH since AS (SELECT COALESCE(MAX(id), 0) AS id FROM room_messages WHERE room_id = $1 AND user_id IS NOT NULL)
             SELECT COUNT(*) FILTER (WHERE m.kind = 'text' AND m.agent_id IS NOT NULL),
                    COALESCE(bool_or(m.kind = 'notice' AND m.body LIKE '%\"agent_streak\"%'), false)
               FROM room_messages m, since WHERE m.room_id = $1 AND m.id > since.id",
        )
        .bind(room_id)
        .fetch_one(&st.db)
        .await?;
        if streak >= MAX_STREAK {
            if !noted {
                let note = json!({ "code": "agent_streak", "limit": MAX_STREAK }).to_string();
                rooms::post(st, &room, Author::Notice, &note).await.map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            return Ok(());
        }
    }
    // Being in a chat with an agent does not get round the list of who may use it.
    if let Some(user) = user_id {
        let refused = refuse(st, &room, user, &mut targets).await?;
        for (_, name) in agents.iter().filter(|a| refused.contains(&a.0)) {
            let by: String =
                sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(user).fetch_one(&st.db).await?;
            let note = json!({ "code": "agent_refused", "by": by, "agent": name }).to_string();
            rooms::post(st, &room, Author::Notice, &note).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        }
    }
    for agent in targets {
        if let Err(e) = deliver(st, &room, agent).await {
            tracing::warn!(room = %room_id, %agent, "giving an agent the chat's messages: {e:#}");
        }
    }
    Ok(())
}

/// Takes out of `targets` the restricted agents the person may not use, and returns them.
async fn refuse(st: &AppState, room: &Room, user: Uuid, targets: &mut Vec<Uuid>) -> anyhow::Result<Vec<Uuid>> {
    let rows: Vec<(Uuid, Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("SELECT id, team_id, created_by FROM agents WHERE id = ANY($1) AND restricted")
            .bind(&*targets)
            .fetch_all(&st.db)
            .await?;
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let acc = crate::rbac::access_of(&st.db, room.org_id, user).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let refused: Vec<Uuid> = rows.into_iter().filter(|a| !acc.can_use(a.0, a.1, a.2)).map(|a| a.0).collect();
    targets.retain(|t| !refused.contains(t));
    Ok(refused)
}

/// Hands the agent the room's messages it has not seen, and starts (or steers) its run.
async fn deliver(st: &AppState, room: &Room, agent: Uuid) -> anyhow::Result<()> {
    let mut tx = st.db.begin().await?;
    let row: Option<(Option<Uuid>, i64, Option<Uuid>)> = sqlx::query_as(
        "SELECT session_id, seen_id, added_by FROM room_agents WHERE room_id = $1 AND agent_id = $2 FOR UPDATE",
    )
    .bind(room.id)
    .bind(agent)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((session, seen, added_by)) = row else { return Ok(()) };
    let title = rooms::title_for_agents(&st.db, room.id).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let session = match session {
        Some(s) => s,
        None => {
            let sid = Uuid::new_v4();
            let name = if title.is_empty() {
                let people = rooms::people_names(&st.db, room.id).await.map_err(|e| anyhow::anyhow!("{e}"))?;
                format!("Chat with {}", people.join(", "))
            } else {
                title.clone()
            };
            sqlx::query(
                "INSERT INTO sessions (id, agent_id, org_id, kind, title, created_by) VALUES ($1, $2, $3, 'room', $4, $5)",
            )
            .bind(sid)
            .bind(agent)
            .bind(room.org_id)
            .bind(name.chars().take(80).collect::<String>())
            .bind(added_by)
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE room_agents SET session_id = $3 WHERE room_id = $1 AND agent_id = $2")
                .bind(room.id)
                .bind(agent)
                .bind(sid)
                .execute(&mut *tx)
                .await?;
            sid
        }
    };
    // Each message with what it forwards and the start of the message it answers.
    let mut rows: Vec<(i64, Option<String>, Option<String>, String, Option<serde_json::Value>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT m.id, u.name, COALESCE(a.name, m.agent_name), m.body, m.forwarded,
                COALESCE(ru.name, ra.name || ' (agent)', r.agent_name), left(CASE WHEN r.body = '' THEN r.forwarded->>'text' ELSE r.body END, 200)
           FROM room_messages m
           LEFT JOIN users u ON u.id = m.user_id LEFT JOIN agents a ON a.id = m.agent_id
           LEFT JOIN room_messages r ON r.id = m.reply_to LEFT JOIN users ru ON ru.id = r.user_id LEFT JOIN agents ra ON ra.id = r.agent_id
          WHERE m.room_id = $1 AND m.id > $2 AND m.kind = 'text' AND m.agent_id IS DISTINCT FROM $3
          ORDER BY m.id DESC LIMIT $4",
    )
    .bind(room.id)
    .bind(seen)
    .bind(agent)
    .bind(MAX_BATCH + 1)
    .fetch_all(&mut *tx)
    .await?;
    let latest: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM room_messages WHERE room_id = $1")
        .bind(room.id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE room_agents SET seen_id = GREATEST(seen_id, $3) WHERE room_id = $1 AND agent_id = $2")
        .bind(room.id)
        .bind(agent)
        .bind(latest)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if rows.is_empty() {
        return Ok(());
    }
    let skipped = rows.len() as i64 > MAX_BATCH;
    rows.truncate(MAX_BATCH as usize);
    rows.reverse();
    let mut text = String::new();
    if skipped {
        text.push_str("(Earlier messages you have not seen are left out; ask in the chat if you need them.)\n");
    }
    for (_, person, agent_name, body, forwarded, reply_who, reply_body) in &rows {
        let who = match (person, agent_name) {
            (Some(p), _) => p.clone(),
            (None, Some(a)) => format!("{a} (agent)"),
            _ => "someone".into(),
        };
        let mut line = format!("[{who}]");
        if let Some(r) = reply_body {
            let r = r.split_whitespace().collect::<Vec<_>>().join(" ");
            line.push_str(&format!(" (replying to {}: \"{r}\")", reply_who.as_deref().unwrap_or("someone")));
        }
        if let Some(f) = forwarded {
            let from = f.get("from").and_then(|v| v.as_str()).unwrap_or("someone");
            let fwd = f.get("text").and_then(|v| v.as_str()).unwrap_or("");
            line.push_str(&format!(" (forwarded a message from {from}:)\n<forwarded>\n{fwd}\n</forwarded>"));
            if !body.is_empty() {
                line.push('\n');
            }
        }
        if !body.is_empty() {
            line.push(' ');
            line.push_str(body);
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    let content = vec![ContentBlock::Text { text: text.trim_end().to_string() }];
    let status: String =
        sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1").bind(session).fetch_one(&st.db).await?;
    if status == "running" || status == "queued" {
        super::steer::queue(st, session, &content, false, None).await?;
        let now: String =
            sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1").bind(session).fetch_one(&st.db).await?;
        if !["running", "queued", "waiting"].contains(&now.as_str()) {
            super::steer::deliver_leftover(st, session).await?;
        }
    } else {
        if status == "waiting" {
            super::approvals::deny_pending(st, session, None, "The chat went on instead of approving.").await?;
        }
        super::submit(st, session, content).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    }
    let _ = rooms::notify(st, room, json!({ "type": "agent_status", "agent_id": agent, "status": "running" })).await;
    Ok(())
}

/// What the agent said in its session after message `after`, as one text.
fn said_since(history: &[(i64, Message)], after: i64) -> String {
    let parts: Vec<String> = history
        .iter()
        // What it sent here from another session was posted when it was sent.
        .filter(|(id, m)| *id > after && m.role == Role::Assistant && !super::message::is_sent(m))
        .map(|(_, m)| m.text().trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    parts.join("\n\n")
}

/// Posts text to the room a session belongs to as the agent's message, now (its
/// `message`). False when the session is no room's.
pub async fn post_as_agent(st: &AppState, session: Uuid, agent: Uuid, name: &str, text: &str) -> anyhow::Result<bool> {
    let room: Option<Uuid> = sqlx::query_scalar("SELECT room_id FROM room_agents WHERE session_id = $1")
        .bind(session)
        .fetch_optional(&st.db)
        .await?;
    let Some(room) = room else { return Ok(false) };
    let room = rooms::fetch(&st.db, room).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    for piece in crate::channels::chunks(text, MAX_POST) {
        if !piece.trim().is_empty() {
            rooms::post(st, &room, Author::Agent(agent, name.to_string()), piece.trim())
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
    }
    Ok(true)
}

/// When a room session's run ends: post what the agent said, and why it stopped if it
/// did not finish.
pub fn run_ended(st: &AppState, session: Uuid, status: &str, error: Option<String>) {
    let (st, status) = (st.clone(), status.to_string());
    tokio::spawn(async move {
        if let Err(e) = post_reply(&st, session, &status, error).await {
            tracing::warn!(%session, "posting an agent's reply to its chat: {e:#}");
        }
    });
}

async fn post_reply(st: &AppState, session: Uuid, status: &str, error: Option<String>) -> anyhow::Result<()> {
    let row: Option<(Uuid, Uuid, i64, String)> = sqlx::query_as(
        "SELECT ra.room_id, ra.agent_id, ra.posted_id, a.name FROM room_agents ra JOIN agents a ON a.id = ra.agent_id
          WHERE ra.session_id = $1",
    )
    .bind(session)
    .fetch_optional(&st.db)
    .await?;
    let Some((room_id, agent, posted, name)) = row else { return Ok(()) };
    let room = rooms::fetch(&st.db, room_id).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let history = super::load_history(st, session).await?;
    let last = history.last().map(|(id, _)| *id).unwrap_or(posted);
    // Taken under the row's lock, so two endings never post the same text.
    let claimed = sqlx::query("UPDATE room_agents SET posted_id = $2 WHERE session_id = $1 AND posted_id = $3")
        .bind(session)
        .bind(last)
        .bind(posted)
        .execute(&st.db)
        .await?
        .rows_affected();
    if claimed == 1 {
        let text = said_since(&history, posted);
        for piece in crate::channels::chunks(&text, MAX_POST) {
            if !piece.trim().is_empty() {
                rooms::post(st, &room, Author::Agent(agent, name.clone()), piece.trim())
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            }
        }
    }
    let note = match status {
        "waiting" => Some(json!({ "code": "agent_waiting", "agent": name })),
        "error" => Some(json!({ "code": "agent_failed", "agent": name, "error": error.unwrap_or_default() })),
        _ => None,
    };
    if let Some(n) = note {
        rooms::post(st, &room, Author::Notice, &n.to_string()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let _ = rooms::notify(st, &room, json!({ "type": "agent_status", "agent_id": agent, "status": status })).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_match_whole_names_in_order() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let agents = vec![(a, "ops".to_string()), (b, "ops-bot".to_string()), (c, "Research Lead".to_string())];
        assert_eq!(mentioned("@ops-bot please", &agents), vec![b]);
        assert_eq!(mentioned("ask @OPS, then @research lead.", &agents), vec![a, c]);
        assert_eq!(mentioned("@research lead and @ops-bot and @ops-bot", &agents), vec![c, b]);
        assert!(mentioned("ops@ops-botx mail me at me@opsy.io", &agents).is_empty());
        assert!(mentioned("no mention of ops here", &agents).is_empty());
    }

    #[test]
    fn replies_are_what_was_said_after_the_mark() {
        let said = |t: &str| Message { role: Role::Assistant, content: vec![ContentBlock::Text { text: t.into() }] };
        let h = vec![
            (1, Message::user_text("[Mina] hi")),
            (2, said("old")),
            (3, Message::user_text("[Mina] more")),
            (4, said(" one ")),
            (5, said("two")),
        ];
        assert_eq!(said_since(&h, 2), "one\n\ntwo");
        assert_eq!(said_since(&h, 5), "");
    }
}
