//! Slack apps through the Events API: Slack posts events to
//! `/api/channels/{id}/slack`, signed with the app's signing secret, and replies go
//! out with chat.postMessage. `GX_SLACK_API` points elsewhere for tests.
use super::{Inbound, HTTP};
use crate::state::AppState;
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

const MAX_MESSAGE: usize = 3500;

fn base() -> String {
    std::env::var("GX_SLACK_API").unwrap_or_else(|_| "https://slack.com/api".into())
}

async fn call(token: &str, method: &str, body: Value) -> anyhow::Result<Value> {
    let v: Value =
        HTTP.post(format!("{}/{method}", base())).bearer_auth(token).json(&body).send().await?.json().await?;
    if v["ok"].as_bool() != Some(true) {
        anyhow::bail!("Slack {method}: {}", v["error"].as_str().unwrap_or("failed"));
    }
    Ok(v)
}

/// The app behind a bot token: team and bot user.
pub async fn auth_test(token: &str) -> anyhow::Result<Value> {
    let v = call(token, "auth.test", json!({})).await?;
    Ok(json!({ "team": v["team"], "user": v["user"], "user_id": v["user_id"], "bot_id": v["bot_id"] }))
}

/// Sends a reply in a markdown block, which Slack renders from standard Markdown; `text`
/// carries the same words for notifications. A piece Slack refuses goes again as plain
/// text.
pub async fn send(token: &str, target: &Value, text: &str) -> anyhow::Result<()> {
    for piece in super::chunks(text, MAX_MESSAGE) {
        let mut body = json!({ "channel": target["channel"], "text": piece });
        if let Some(ts) = target.get("thread_ts").filter(|t| !t.is_null()) {
            body["thread_ts"] = ts.clone();
        }
        let mut md = body.clone();
        md["blocks"] = json!([{ "type": "markdown", "text": piece }]);
        match call(token, "chat.postMessage", md).await {
            Err(e) if e.to_string().starts_with("Slack ") => {
                tracing::warn!("Slack refused the markdown block, sending the reply plain: {e}");
                call(token, "chat.postMessage", body).await?;
            }
            r => {
                r?;
            }
        }
    }
    Ok(())
}

/// Uploads a file into the conversation (in the thread, if any). Needs the `files:write`
/// scope.
pub async fn send_file(token: &str, target: &Value, name: &str, data: Vec<u8>) -> anyhow::Result<()> {
    let len = data.len().to_string();
    let v: Value = HTTP
        .post(format!("{}/files.getUploadURLExternal", base()))
        .bearer_auth(token)
        .form(&[("filename", name), ("length", len.as_str())])
        .send()
        .await?
        .json()
        .await?;
    if v["ok"].as_bool() != Some(true) {
        anyhow::bail!("Slack files.getUploadURLExternal: {}", v["error"].as_str().unwrap_or("failed"));
    }
    let (Some(url), Some(file)) = (v["upload_url"].as_str(), v["file_id"].as_str()) else {
        anyhow::bail!("Slack files.getUploadURLExternal: no upload URL");
    };
    HTTP.post(url).body(data).send().await?.error_for_status()?;
    let mut body = json!({ "files": [{ "id": file, "title": name }], "channel_id": target["channel"] });
    if let Some(ts) = target.get("thread_ts").filter(|t| !t.is_null()) {
        body["thread_ts"] = ts.clone();
    }
    call(token, "files.completeUploadExternal", body).await?;
    Ok(())
}

pub fn signature(secret: &str, ts: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(format!("v0:{ts}:").as_bytes());
    mac.update(body);
    format!("v0={}", hex::encode(mac.finalize().into_bytes()))
}

fn verify(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
    let ts = h("x-slack-request-timestamp");
    let fresh = ts.parse::<i64>().is_ok_and(|t| (chrono::Utc::now().timestamp() - t).abs() <= 300);
    let expected = signature(secret, ts, body);
    // Constant-time comparison.
    fresh
        && expected.len() == h("x-slack-signature").len()
        && expected.bytes().zip(h("x-slack-signature").bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// An enabled Slack account attached to no agent: it passes Slack's URL check, so it can
/// be set up before it is attached, and nobody answers what is written to it.
async fn unattached(st: &AppState, id: Uuid, headers: &HeaderMap, body: &[u8]) -> Response {
    let enc: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT secrets_enc FROM agent_channels WHERE id = $1 AND kind = 'slack' AND enabled AND agent_id IS NULL",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await
    .ok()
    .flatten();
    let secret = enc
        .and_then(|e| st.crypto.open(&e).ok())
        .and_then(|b| serde_json::from_slice::<super::Secrets>(&b).ok())
        .and_then(|s| s.signing_secret);
    let Some(secret) = secret else { return StatusCode::NOT_FOUND.into_response() };
    if !verify(&secret, headers, body) {
        return (StatusCode::UNAUTHORIZED, "bad signature").into_response();
    }
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if v["type"] == "url_verification" {
        return Json(json!({ "challenge": v["challenge"] })).into_response();
    }
    StatusCode::OK.into_response()
}

/// POST /api/channels/{id}/slack: Slack's Events API.
pub async fn events(State(st): State<AppState>, Path(id): Path<Uuid>, headers: HeaderMap, body: Bytes) -> Response {
    let ch = match super::load(&st, id).await {
        Ok(Some(ch)) if ch.kind == "slack" => ch,
        Ok(None) => return unattached(&st, id, &headers, &body).await,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let Some(secret) = ch.secrets.signing_secret.as_deref() else { return StatusCode::NOT_FOUND.into_response() };
    if !verify(secret, &headers, &body) {
        return (StatusCode::UNAUTHORIZED, "bad signature").into_response();
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    match v["type"].as_str() {
        Some("url_verification") => {
            let _ = sqlx::query("UPDATE agent_channels SET status = 'connected', last_error = NULL WHERE id = $1")
                .bind(id)
                .execute(&st.db)
                .await;
            Json(json!({ "challenge": v["challenge"] })).into_response()
        }
        // Slack retries when the answer is slow; the first delivery is being handled.
        Some("event_callback") if headers.get("x-slack-retry-num").is_none() => {
            tokio::spawn(async move {
                if let Err(e) = handle(&st, &ch, &v["event"]).await {
                    tracing::warn!(channel = %ch.id, "slack event: {e:#}");
                }
            });
            StatusCode::OK.into_response()
        }
        _ => StatusCode::OK.into_response(),
    }
}

async fn display_name(token: &str, user: &str) -> String {
    match call(token, "users.info", json!({ "user": user })).await {
        Ok(v) => {
            let p = &v["user"]["profile"];
            [p["display_name"].as_str(), p["real_name"].as_str(), v["user"]["name"].as_str()]
                .into_iter()
                .flatten()
                .find(|s| !s.is_empty())
                .unwrap_or(user)
                .to_string()
        }
        Err(_) => user.to_string(),
    }
}

async fn handle(st: &AppState, ch: &super::Channel, ev: &Value) -> anyhow::Result<()> {
    if !ev["bot_id"].is_null() || !ev["subtype"].is_null() {
        return Ok(());
    }
    let (Some(channel), Some(user), Some(ts)) = (ev["channel"].as_str(), ev["user"].as_str(), ev["ts"].as_str()) else {
        return Ok(());
    };
    let (key, target, group) = match ev["type"].as_str() {
        Some("message") if ev["channel_type"].as_str() == Some("im") => {
            (format!("im:{channel}"), json!({ "channel": channel }), false)
        }
        Some("app_mention") if ch.groups => {
            let root = ev["thread_ts"].as_str().unwrap_or(ts);
            (format!("{channel}:{root}"), json!({ "channel": channel, "thread_ts": root }), true)
        }
        _ => return Ok(()),
    };
    let bot = ch.info["user_id"].as_str().unwrap_or("");
    let text = ev["text"].as_str().unwrap_or("").replace(&format!("<@{bot}>"), "");
    super::inbound(
        st,
        ch,
        Inbound {
            key,
            target,
            user_id: user.to_string(),
            username: None,
            display: display_name(&ch.secrets.bot_token, user).await,
            text,
            group,
        },
    )
    .await
}
