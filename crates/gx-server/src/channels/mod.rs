//! Channels: people talk to an agent from Telegram (long polling), Slack (Events API),
//! or a service a plugin brings, such as Matrix (through the plugin's bridge, see
//! [`plugin`]). Each conversation (a Telegram chat, a Slack DM or thread, a Matrix room)
//! is one session of kind `channel`; when a run ends, its reply is posted back where the
//! message came from.
mod markdown;
pub mod plugin;
pub mod slack;
pub mod telegram;

use crate::{runtime, state::AppState};
use gx_llm::{ContentBlock, Role};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};
use uuid::Uuid;

pub const KINDS: &[&str] = &["telegram", "slack", "plugin"];

/// SQL for the service a channel `c` talks on ("Telegram", "Slack", or the plugin
/// channel's title), given its plugin joined as `p`.
pub const SERVICE_SQL: &str = "CASE c.kind WHEN 'telegram' THEN 'Telegram' WHEN 'slack' THEN 'Slack'
     ELSE COALESCE(p.channels -> c.plugin_channel ->> 'title', c.plugin_channel, c.kind) END";
/// Longest message accepted from a channel.
const MAX_TEXT: usize = 20_000;

pub(crate) static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .user_agent("GenesisX-Channels/1")
        .timeout(Duration::from_secs(60))
        .build()
        .expect("http client")
});

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Secrets {
    #[serde(default)]
    pub bot_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_secret: Option<String>,
    /// A plugin channel's settings, by placeholder name.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub vars: std::collections::HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Channel {
    pub id: Uuid,
    pub agent_id: Uuid,
    pub kind: String,
    pub secrets: Secrets,
    pub allowed: Vec<String>,
    /// Anyone who writes gets an answer, whoever is listed.
    pub everyone: bool,
    pub groups: bool,
    pub info: Value,
    /// Anyone may talk when nobody is listed (a closed workspace such as Slack's).
    pub open: bool,
    /// For a plugin channel: the installed plugin and its channel's name.
    pub plugin: Option<(Uuid, String)>,
}

/// An enabled channel attached to an agent (whose plugin, if any, is enabled too).
pub async fn load(st: &AppState, id: Uuid) -> anyhow::Result<Option<Channel>> {
    type Row = (Uuid, Uuid, String, Vec<u8>, Vec<String>, bool, bool, Value, Option<Uuid>, Option<String>, bool);
    let row: Option<Row> = sqlx::query_as(
        "SELECT c.id, c.agent_id, c.kind, c.secrets_enc, c.allowed, c.everyone, c.groups, c.info, c.plugin_id, c.plugin_channel,
                COALESCE((p.channels -> c.plugin_channel ->> 'open')::boolean, false)
         FROM agent_channels c LEFT JOIN agent_plugins p ON p.id = c.plugin_id
         WHERE c.id = $1 AND c.enabled AND c.agent_id IS NOT NULL AND (c.plugin_id IS NULL OR p.enabled)",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let Some((id, agent_id, kind, enc, allowed, everyone, groups, info, plugin_id, plugin_channel, open)) = row else {
        return Ok(None);
    };
    let secrets = serde_json::from_slice(&st.crypto.open(&enc)?)?;
    let open = open || kind == "slack";
    let plugin = plugin_id.zip(plugin_channel);
    Ok(Some(Channel { id, agent_id, kind, secrets, allowed, everyone, groups, info, open, plugin }))
}

/// A message someone sent the bot.
pub struct Inbound {
    /// The conversation: a Telegram chat, a Slack DM or thread.
    pub key: String,
    /// Where replies go.
    pub target: Value,
    pub user_id: String,
    pub username: Option<String>,
    pub display: String,
    pub text: String,
    /// From a group or channel, where several people may talk.
    pub group: bool,
}

pub(super) fn allowed(ch: &Channel, m: &Inbound) -> bool {
    if ch.everyone {
        return true;
    }
    if ch.allowed.is_empty() {
        // A Slack workspace is already a closed group; a Telegram bot is public.
        return ch.open;
    }
    let mut keys = vec![m.user_id.to_lowercase()];
    if let Some(u) = &m.username {
        keys.push(format!("@{}", u.to_lowercase()));
    }
    ch.allowed.iter().any(|a| keys.contains(&a.trim().to_lowercase()))
}

async fn reply(st: &AppState, ch: &Channel, target: &Value, text: &str) {
    let res = match ch.kind.as_str() {
        "telegram" => telegram::send(&ch.secrets.bot_token, target, text).await,
        "plugin" => plugin::send(st, ch, target, text).await,
        _ => slack::send(&ch.secrets.bot_token, target, text).await,
    };
    if let Err(e) = res {
        tracing::warn!(channel = %ch.id, "could not post to the channel: {e:#}");
        let _ = sqlx::query("UPDATE agent_channels SET last_error = $2 WHERE id = $1")
            .bind(ch.id)
            .bind(format!("sending: {e:#}"))
            .execute(&st.db)
            .await;
    }
}

/// Posts text to the channel thread a session belongs to, now (the agent's `message`).
/// False when the session has none.
pub async fn post_to_session(st: &AppState, session: Uuid, text: &str) -> bool {
    let row: Option<(Uuid, Value)> =
        sqlx::query_as("SELECT channel_id, target FROM channel_threads WHERE session_id = $1")
            .bind(session)
            .fetch_optional(&st.db)
            .await
            .ok()
            .flatten();
    let Some((channel, target)) = row else { return false };
    let Ok(Some(ch)) = load(st, channel).await else { return false };
    reply(st, &ch, &target, text).await;
    true
}

async fn thread_session(st: &AppState, ch: &Channel, key: &str) -> anyhow::Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT session_id FROM channel_threads WHERE channel_id = $1 AND key = $2")
        .bind(ch.id)
        .bind(key)
        .fetch_optional(&st.db)
        .await?)
}

/// Start the conversation's session, unless another message of it got there first.
async fn open_thread(st: &AppState, ch: &Channel, key: &str, target: &Value) -> anyhow::Result<Uuid> {
    let sid = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO sessions (id, agent_id, org_id, kind, created_by)
         SELECT $1, a.id, a.org_id, 'channel', c.created_by FROM agents a JOIN agent_channels c ON c.agent_id = a.id
         WHERE c.id = $2",
    )
    .bind(sid)
    .bind(ch.id)
    .execute(&mut *tx)
    .await?;
    let n = sqlx::query(
        "INSERT INTO channel_threads (channel_id, key, session_id, target) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
    )
    .bind(ch.id)
    .bind(key)
    .bind(sid)
    .bind(target)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    Ok(if n == 0 {
        // Another message of the same conversation got there first.
        tx.rollback().await?;
        thread_session(st, ch, key).await?.ok_or_else(|| anyhow::anyhow!("lost the conversation"))?
    } else {
        tx.commit().await?;
        sid
    })
}

/// Handle a message: commands, or hand it to the conversation's session.
pub async fn inbound(st: &AppState, ch: &Channel, m: Inbound) -> anyhow::Result<()> {
    if !allowed(ch, &m) {
        sqlx::query(
            "INSERT INTO channel_refused (channel_id, user_key, display) VALUES ($1,$2,$3)
             ON CONFLICT (channel_id, user_key) DO UPDATE SET display = EXCLUDED.display, at = now()",
        )
        .bind(ch.id)
        .bind(&m.user_id)
        .bind(&m.display)
        .execute(&st.db)
        .await?;
        return Ok(());
    }
    sqlx::query("UPDATE agent_channels SET last_event_at = now(), status = 'connected' WHERE id = $1")
        .bind(ch.id)
        .execute(&st.db)
        .await?;
    let text: String = m.text.trim().chars().take(MAX_TEXT).collect();
    if text.is_empty() {
        return Ok(());
    }
    let command = text.split_whitespace().next().unwrap_or("").split('@').next().unwrap_or("");
    match command {
        "/start" | "/help" => {
            let agent: String =
                sqlx::query_scalar("SELECT name FROM agents WHERE id = $1").bind(ch.agent_id).fetch_one(&st.db).await?;
            let hello = format!("This is {agent}, an agent on Genesis X. Write what you need and the answer comes here.\n/new starts a new conversation, /stop stops the current run.");
            reply(st, ch, &m.target, &hello).await;
            return Ok(());
        }
        "/new" => {
            // The greeting is in the language the person wrote in last.
            let last: Option<String> = sqlx::query_scalar(
                "SELECT m.content::text FROM channel_threads t JOIN messages m ON m.session_id = t.session_id
                 WHERE t.channel_id = $1 AND t.key = $2 AND m.role = 'user' ORDER BY m.id DESC LIMIT 1",
            )
            .bind(ch.id)
            .bind(&m.key)
            .fetch_optional(&st.db)
            .await?;
            let lang = if last.is_some_and(|t| t.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))) {
                crate::mail::Lang::Ko
            } else {
                crate::mail::Lang::En
            };
            sqlx::query("DELETE FROM channel_threads WHERE channel_id = $1 AND key = $2")
                .bind(ch.id)
                .bind(&m.key)
                .execute(&st.db)
                .await?;
            // The new conversation opens with the agent greeting the person; it is posted
            // here when the run ends.
            let session = open_thread(st, ch, &m.key, &m.target).await?;
            let greet = crate::api::chat::session_start(lang);
            runtime::submit(st, session, vec![ContentBlock::Text { text: greet }])
                .await
                .map_err(|e| anyhow::anyhow!("{e:?}"))?;
            return Ok(());
        }
        "/stop" => {
            let msg = match thread_session(st, ch, &m.key).await? {
                Some(s) => {
                    runtime::stop(st, s, None).await?;
                    "Stopped."
                }
                None => "Nothing is running.",
            };
            reply(st, ch, &m.target, msg).await;
            return Ok(());
        }
        _ => {}
    }
    let session = match thread_session(st, ch, &m.key).await? {
        Some(s) => s,
        None => open_thread(st, ch, &m.key, &m.target).await?,
    };
    let body = if m.group { format!("{}: {text}", m.display) } else { crate::api::chat::unframed(text) };
    let content = vec![ContentBlock::Text { text: body }];
    let status: String =
        sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1").bind(session).fetch_one(&st.db).await?;
    if status == "running" || status == "queued" {
        // Read by the run at its next step, as when someone writes in the panel.
        runtime::steer::queue(st, session, &content, false, None).await?;
        let now: String =
            sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1").bind(session).fetch_one(&st.db).await?;
        if !["running", "queued", "waiting"].contains(&now.as_str()) {
            runtime::steer::deliver_leftover(st, session).await?;
        }
        return Ok(());
    }
    if status == "waiting" {
        runtime::approvals::replied_instead(st, session, None).await?;
    }
    runtime::submit(st, session, content).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
    Ok(())
}

/// Sends a file the agent sent in a channel's session to the channel. When that fails,
/// the conversation hears which file did not arrive.
async fn deliver_file(st: &AppState, ch: &Channel, target: &Value, f: &SentFile) {
    // What each service takes: Telegram bots 50 MB, plugins their own limit, and Slack
    // more than is sensible to hold in memory to send.
    let max = match ch.kind.as_str() {
        "telegram" => 50 << 20,
        "plugin" => plugin::MAX_FILE as u64,
        _ => 100 << 20,
    };
    let res = match crate::api::attachments::bytes(st, f.id, max).await {
        Ok(data) => match ch.kind.as_str() {
            "telegram" => telegram::send_file(&ch.secrets.bot_token, target, &f.name, &f.media_type, data).await,
            "plugin" => plugin::send_file(st, ch, target, &f.name, &f.media_type, data).await,
            _ => slack::send_file(&ch.secrets.bot_token, target, &f.name, data).await,
        },
        Err(e) => Err(e),
    };
    if let Err(e) = res {
        tracing::warn!(channel = %ch.id, "could not send a file to the channel: {e:#}");
        let hint = if ch.kind == "slack" { " (the Slack app needs the files:write scope)" } else { "" };
        reply(st, ch, target, &format!("I could not attach {}{hint}: {e:#}", f.name)).await;
    }
}

#[derive(Debug, Clone, PartialEq)]
struct SentFile {
    id: Uuid,
    name: String,
    media_type: String,
}

/// The files the agent sent since the person last wrote, oldest first.
fn sent_files(history: &[(i64, gx_llm::Message)]) -> Vec<SentFile> {
    let mut out = Vec::new();
    for (_, m) in history.iter().rev() {
        let words = m
            .content
            .iter()
            .any(|c| matches!(c, ContentBlock::Text { .. } | ContentBlock::Image { .. } | ContentBlock::File { .. }));
        if m.role == Role::User && words {
            break;
        }
        for b in m.content.iter().rev() {
            if let ContentBlock::ToolResult { content, .. } = b {
                for p in content.iter().rev() {
                    if let gx_llm::ToolResultPart::File { id, name, media_type, .. } = p {
                        if let Ok(id) = id.parse() {
                            out.push(SentFile { id, name: name.clone(), media_type: media_type.clone() });
                        }
                    }
                }
            }
        }
    }
    out.reverse();
    out
}

/// What the agent said since the person last wrote.
async fn reply_text(st: &AppState, session: Uuid) -> String {
    let history = runtime::load_history(st, session).await.unwrap_or_default();
    let mut parts = Vec::new();
    for (_, m) in history.iter().rev() {
        let words = m
            .content
            .iter()
            .any(|c| matches!(c, ContentBlock::Text { .. } | ContentBlock::Image { .. } | ContentBlock::File { .. }));
        if m.role == Role::User && words {
            break;
        }
        // What it sent here from another session was posted when it was sent.
        if m.role == Role::Assistant && !runtime::message::is_sent(m) {
            let t = m.text();
            if !t.trim().is_empty() {
                parts.push(t.trim().to_string());
            }
        }
    }
    parts.reverse();
    parts.join("\n\n")
}

/// What the chat is told while the run waits for a person: what it needs, and where
/// to give it. Questions are answered by replying; secrets and the screen are given in
/// the panel, never in the chat.
async fn waiting_text(st: &AppState, session: Uuid) -> String {
    let url = st.cfg.public_url.trim_end_matches('/');
    let asked: Vec<(String, Value)> = sqlx::query_as(
        "SELECT kind, input FROM approvals WHERE session_id = $1 AND status = 'pending' ORDER BY created_at",
    )
    .bind(session)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default();
    let has = |kind: &str| asked.iter().any(|(k, _)| k == kind);
    if asked.iter().all(|(k, _)| k == "question") && !asked.is_empty() {
        // What it said as it asked comes along: a reply starts a new turn, after which it
        // is not sent any more.
        let history = runtime::load_history(st, session).await.unwrap_or_default();
        let said = history.last().filter(|(_, m)| m.role == Role::Assistant).map(|(_, m)| m.text());
        said.map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .into_iter()
            .chain(asked.iter().map(|(_, input)| runtime::question::chat_text(input)))
            .collect::<Vec<_>>()
            .join("\n\n")
    } else if has("secret") {
        format!("I need a login or key to go on. Do not send it here: enter it in Genesis X, {url}/chat/{session}")
    } else if has("takeover") {
        format!("I need a person to take over the computer's screen for a step (signing in, a verification). Open it in Genesis X: {url}/chat/{session}")
    } else {
        format!("A tool call needs approval before I can go on. Decide in Genesis X: {url}/approvals")
    }
}

/// Post how a run ended to the channel its session belongs to, if any.
pub fn run_ended(st: &AppState, session: Uuid, status: &str, error: Option<String>) {
    let (st, status) = (st.clone(), status.to_string());
    tokio::spawn(async move {
        let row: Option<(Uuid, Value)> =
            sqlx::query_as("SELECT channel_id, target FROM channel_threads WHERE session_id = $1")
                .bind(session)
                .fetch_optional(&st.db)
                .await
                .ok()
                .flatten();
        let Some((channel, target)) = row else { return };
        let Ok(Some(ch)) = load(&st, channel).await else { return };
        let text = match status.as_str() {
            "waiting" => waiting_text(&st, session).await,
            "error" => format!("The run failed: {}", error.unwrap_or_default()),
            _ => reply_text(&st, session).await,
        };
        if !text.trim().is_empty() {
            reply(&st, &ch, &target, &text).await;
        }
        // Files go once the run is over, not when it pauses for an approval.
        if status != "waiting" {
            let history = runtime::load_history(&st, session).await.unwrap_or_default();
            for f in sent_files(&history) {
                deliver_file(&st, &ch, &target, &f).await;
            }
        }
    });
}

/// Split text into pieces of at most `max` characters, at line breaks when possible.
pub(crate) fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.split_inclusive('\n') {
        if cur.chars().count() + line.chars().count() > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if line.chars().count() > max {
            let cs: Vec<char> = line.chars().collect();
            for piece in cs.chunks(max) {
                out.push(piece.iter().collect());
            }
        } else {
            cur.push_str(line);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Keep one poller running per enabled Telegram or plugin channel attached to an agent. A changed channel, or
/// an updated plugin, restarts its poller.
pub fn spawn(st: AppState) {
    tokio::spawn(async move {
        let mut running: std::collections::HashMap<Uuid, (chrono::DateTime<chrono::Utc>, tokio::task::JoinHandle<()>)> =
            Default::default();
        loop {
            let rows: Vec<(Uuid, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
                "SELECT c.id, c.kind, GREATEST(c.updated_at, p.updated_at) FROM agent_channels c
                 LEFT JOIN agent_plugins p ON p.id = c.plugin_id
                 WHERE c.kind IN ('telegram', 'plugin') AND c.enabled AND c.agent_id IS NOT NULL
                   AND (c.plugin_id IS NULL OR p.enabled)",
            )
            .fetch_all(&st.db)
            .await
            .unwrap_or_default();
            running.retain(|id, (at, task)| {
                let keep = rows.iter().any(|(i, _, a)| i == id && a == at) && !task.is_finished();
                if !keep {
                    task.abort();
                }
                keep
            });
            for (id, kind, at) in rows {
                running.entry(id).or_insert_with(|| {
                    let task = if kind == "plugin" {
                        tokio::spawn(plugin::poll(st.clone(), id))
                    } else {
                        tokio::spawn(telegram::poll(st.clone(), id))
                    };
                    (at, task)
                });
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chunks_split_at_lines_and_long_lines() {
        assert_eq!(chunks("ab\ncd\n", 4), vec!["ab\n", "cd\n"]);
        assert_eq!(chunks("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        assert_eq!(chunks("hi", 4000), vec!["hi"]);
    }

    #[test]
    fn telegram_needs_a_list_and_slack_does_not() {
        let mut ch = Channel {
            id: Uuid::nil(),
            agent_id: Uuid::nil(),
            kind: "telegram".into(),
            secrets: Secrets::default(),
            allowed: vec![],
            everyone: false,
            groups: true,
            info: json!({}),
            open: false,
            plugin: None,
        };
        let m = Inbound {
            key: "1".into(),
            target: json!({}),
            user_id: "42".into(),
            username: Some("Mina".into()),
            display: "Mina".into(),
            text: "hi".into(),
            group: false,
        };
        assert!(!allowed(&ch, &m));
        ch.allowed = vec!["@mina".into()];
        assert!(allowed(&ch, &m));
        ch.allowed = vec!["42".into()];
        assert!(allowed(&ch, &m));
        ch.allowed = vec![];
        ch.open = true;
        assert!(allowed(&ch, &m));
        // Everyone: also when others are listed, and on a public bot.
        ch.open = false;
        ch.allowed = vec!["@someone".into()];
        assert!(!allowed(&ch, &m));
        ch.everyone = true;
        assert!(allowed(&ch, &m));
    }

    #[test]
    fn files_sent_since_the_person_last_wrote() {
        use gx_llm::{Message, ToolResultPart};
        let file = |name: &str| ToolResultPart::File {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            media_type: "text/plain".into(),
            size: 1,
        };
        let result = |parts: Vec<ToolResultPart>| Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult { tool_use_id: "t".into(), content: parts, is_error: false }],
        };
        let said = |t: &str| Message { role: Role::Assistant, content: vec![ContentBlock::Text { text: t.into() }] };
        let h = vec![
            (1, Message::user_text("make a report")),
            (2, result(vec![ToolResultPart::Text { text: "Sent".into() }, file("old.txt")])),
            (3, Message::user_text("and a chart")),
            (4, said("working")),
            (5, result(vec![ToolResultPart::Text { text: "Sent".into() }, file("a.txt")])),
            (6, result(vec![file("b.png")])),
            (7, said("done")),
        ];
        let names: Vec<String> = sent_files(&h).into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["a.txt", "b.png"]);
        assert!(sent_files(&h[..3]).is_empty());
    }
}
