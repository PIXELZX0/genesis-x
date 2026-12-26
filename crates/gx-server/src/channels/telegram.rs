//! Telegram bots through the Bot API, with long polling (getUpdates): Genesis X needs
//! no public URL. `GX_TELEGRAM_API` points elsewhere for tests.
use super::{Inbound, HTTP};
use crate::state::AppState;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

const MAX_MESSAGE: usize = 4000;

fn base() -> String {
    std::env::var("GX_TELEGRAM_API").unwrap_or_else(|_| "https://api.telegram.org".into())
}

async fn call(token: &str, method: &str, body: Value, timeout: Duration) -> anyhow::Result<Value> {
    let res = HTTP.post(format!("{}/bot{token}/{method}", base())).timeout(timeout).json(&body).send().await?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if v.get("ok") != Some(&Value::Bool(true)) {
        let why = v
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("HTTP {status}"));
        anyhow::bail!("Telegram {method}: {why}");
    }
    Ok(v["result"].clone())
}

/// The bot behind a token: `{"id": …, "username": …}`.
pub async fn get_me(token: &str) -> anyhow::Result<Value> {
    let me = call(token, "getMe", json!({}), Duration::from_secs(15)).await?;
    Ok(json!({ "id": me["id"], "username": me["username"] }))
}

/// Sends a reply, its Markdown as Telegram HTML. A piece Telegram cannot parse goes
/// again as plain text.
pub async fn send(token: &str, target: &Value, text: &str) -> anyhow::Result<()> {
    let timeout = Duration::from_secs(30);
    for piece in super::chunks(text, MAX_MESSAGE) {
        let html = json!({ "chat_id": target["chat_id"], "text": super::markdown::telegram_html(&piece), "parse_mode": "HTML" });
        match call(token, "sendMessage", html, timeout).await {
            Err(e) if e.to_string().contains("Bad Request") => {
                tracing::warn!("Telegram refused the formatted reply, sending it plain: {e}");
                call(token, "sendMessage", json!({ "chat_id": target["chat_id"], "text": piece }), timeout).await?;
            }
            r => {
                r?;
            }
        }
    }
    Ok(())
}

/// Sends a file as a document, and what the `speak` tool made as a voice message.
pub async fn send_file(token: &str, target: &Value, name: &str, media_type: &str, data: Vec<u8>) -> anyhow::Result<()> {
    let chat = match &target["chat_id"] {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let part = reqwest::multipart::Part::bytes(data).file_name(name.to_string()).mime_str(media_type)?;
    // Voice messages take MP3 and Ogg; anything else goes as it is.
    let voice = matches!((name, media_type), ("voice.mp3", "audio/mpeg") | ("voice.ogg", "audio/ogg"));
    let (method, field) = if voice { ("sendVoice", "voice") } else { ("sendDocument", "document") };
    let form = reqwest::multipart::Form::new().text("chat_id", chat).part(field, part);
    let res = HTTP
        .post(format!("{}/bot{token}/{method}", base()))
        .timeout(Duration::from_secs(300))
        .multipart(form)
        .send()
        .await?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if v.get("ok") != Some(&Value::Bool(true)) {
        let why = v["description"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {status}"));
        anyhow::bail!("Telegram {method}: {why}");
    }
    Ok(())
}

/// Fetch updates for one channel until it is disabled, deleted or changed (then the
/// supervisor in [`super::spawn`] aborts this task and starts a new one).
pub async fn poll(st: AppState, id: Uuid) {
    let mut backoff = 2;
    let mut cleared = false;
    loop {
        let ch = match super::load(&st, id).await {
            Ok(Some(ch)) => ch,
            _ => return,
        };
        let token = ch.secrets.bot_token.clone();
        if !cleared {
            // getUpdates fails while a webhook is set.
            let _ = call(&token, "deleteWebhook", json!({}), Duration::from_secs(15)).await;
            cleared = true;
        }
        let cursor: Option<i64> = sqlx::query_scalar("SELECT cursor FROM agent_channels WHERE id = $1")
            .bind(id)
            .fetch_one(&st.db)
            .await
            .ok()
            .flatten();
        let body = json!({ "offset": cursor, "timeout": 25, "allowed_updates": ["message"] });
        match call(&token, "getUpdates", body, Duration::from_secs(40)).await {
            Ok(updates) => {
                backoff = 2;
                let _ = sqlx::query(
                    "UPDATE agent_channels SET status = 'connected', last_error = NULL WHERE id = $1 AND status IS DISTINCT FROM 'connected'",
                )
                .bind(id)
                .execute(&st.db)
                .await;
                // Settings may have changed during the long poll (someone allowed).
                let ch = match super::load(&st, id).await {
                    Ok(Some(ch)) => ch,
                    _ => return,
                };
                for u in updates.as_array().into_iter().flatten() {
                    let Some(uid) = u["update_id"].as_i64() else { continue };
                    let _ = sqlx::query("UPDATE agent_channels SET cursor = $2 WHERE id = $1")
                        .bind(id)
                        .bind(uid + 1)
                        .execute(&st.db)
                        .await;
                    if let Some(m) = u.get("message") {
                        if let Err(e) = handle(&st, &ch, m).await {
                            tracing::warn!(channel = %id, "telegram message: {e:#}");
                        }
                    }
                }
            }
            Err(e) => {
                let _ = sqlx::query("UPDATE agent_channels SET status = 'error', last_error = $2 WHERE id = $1")
                    .bind(id)
                    .bind(format!("{e:#}"))
                    .execute(&st.db)
                    .await;
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
            }
        }
    }
}

async fn handle(st: &AppState, ch: &super::Channel, m: &Value) -> anyhow::Result<()> {
    let from = &m["from"];
    if from["is_bot"].as_bool() == Some(true) {
        return Ok(());
    }
    let Some(chat_id) = m["chat"]["id"].as_i64() else { return Ok(()) };
    let group = m["chat"]["type"].as_str() != Some("private");
    // A voice note or audio file is transcribed with the organization's speech model.
    let voice = m["voice"]["file_id"].as_str().or(m["audio"]["file_id"].as_str()).map(str::to_string);
    let Some(mut text) = m["text"]
        .as_str()
        .or(m["caption"].as_str())
        .map(str::to_string)
        .or_else(|| voice.as_ref().map(|_| String::new()))
    else {
        return Ok(());
    };
    if group {
        if !ch.groups {
            return Ok(());
        }
        // In groups, answer only when addressed.
        let handle = format!("@{}", ch.info["username"].as_str().unwrap_or(""));
        let mentioned = text.to_lowercase().contains(&handle.to_lowercase());
        let replied = m["reply_to_message"]["from"]["id"] == ch.info["id"] && !ch.info["id"].is_null();
        if !mentioned && !replied {
            return Ok(());
        }
        if mentioned {
            let at = text.to_lowercase().find(&handle.to_lowercase()).unwrap_or(0);
            text.replace_range(at..at + handle.len(), "");
        }
    }
    let username = from["username"].as_str().map(str::to_string);
    let name =
        [from["first_name"].as_str(), from["last_name"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let display = match (&username, name.is_empty()) {
        (Some(u), false) => format!("{name} (@{u})"),
        (Some(u), true) => format!("@{u}"),
        (None, _) => name,
    };
    let _ = call(
        &ch.secrets.bot_token,
        "sendChatAction",
        json!({ "chat_id": chat_id, "action": "typing" }),
        Duration::from_secs(10),
    )
    .await;
    let mut msg = Inbound {
        key: chat_id.to_string(),
        target: json!({ "chat_id": chat_id }),
        user_id: from["id"].as_i64().map(|i| i.to_string()).unwrap_or_default(),
        username,
        display,
        text,
        group,
    };
    if let Some(file_id) = voice.filter(|_| msg.text.trim().is_empty()) {
        // Only for people the bot talks to: transcribing costs the organization.
        msg.text = if super::allowed(ch, &msg) {
            match voice_text(st, ch, &file_id, m).await {
                Ok(Some(t)) if !t.is_empty() => format!("(voice message) {t}"),
                Ok(Some(_)) => "(voice message with no words in it)".into(),
                Ok(None) => "(voice message: speech to text is off in Genesis X, so it could not be read)".into(),
                Err(e) => {
                    tracing::warn!(channel = %ch.id, "could not transcribe a voice message: {e}");
                    format!("(voice message that could not be transcribed: {e})")
                }
            }
        } else {
            "(voice message)".into()
        };
    }
    super::inbound(st, ch, msg).await
}

/// Download a voice note from Telegram and transcribe it; `None` when the organization
/// has no speech-to-text model.
async fn voice_text(st: &AppState, ch: &super::Channel, file_id: &str, m: &Value) -> anyhow::Result<Option<String>> {
    let token = &ch.secrets.bot_token;
    let f = call(token, "getFile", json!({ "file_id": file_id }), Duration::from_secs(30)).await?;
    let path = f["file_path"].as_str().ok_or_else(|| anyhow::anyhow!("Telegram gave no file path"))?;
    let res = HTTP.get(format!("{}/file/bot{token}/{path}", base())).timeout(Duration::from_secs(60)).send().await?;
    anyhow::ensure!(res.status().is_success(), "Telegram file download: HTTP {}", res.status());
    let bytes = res.bytes().await?.to_vec();
    let media_type =
        m["voice"]["mime_type"].as_str().or(m["audio"]["mime_type"].as_str()).unwrap_or("audio/ogg").to_string();
    crate::api::speech::transcribe_for_agent(st, ch.agent_id, gx_llm::Audio { bytes, media_type }).await
}
