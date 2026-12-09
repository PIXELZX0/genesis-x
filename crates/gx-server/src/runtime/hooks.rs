//! Hooks: HTTP POSTs to URLs an agent's managers configure, before and after tool
//! calls and when a run ends. Each request is signed with the hook's secret:
//! `X-GX-Signature: sha256=<hex HMAC-SHA256 of "<timestamp>.<body>">`, with the
//! timestamp in `X-GX-Timestamp`. A blocking before-tool hook decides whether the
//! call runs; when it fails or times out the call is denied (fails closed).
use super::{policy::glob, tools::AgentRow};
use crate::state::AppState;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::{sync::LazyLock, time::Duration};
use uuid::Uuid;

pub const EVENTS: &[&str] = &["before_tool", "after_tool", "run_end"];
pub const MAX_TIMEOUT_MS: i32 = 30_000;
/// Tool output sent to after-tool hooks is cut to this many characters.
const MAX_OUTPUT: usize = 10_000;

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .user_agent("GenesisX-Hooks/1")
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("http client")
});

struct Hook {
    id: Uuid,
    url: String,
    blocking: bool,
    timeout_ms: i32,
    secret: String,
}

async fn hooks_for(st: &AppState, agent: Uuid, event: &str, tool: Option<&str>) -> Vec<Hook> {
    let rows: Vec<(Uuid, String, Vec<String>, bool, i32, Vec<u8>)> = sqlx::query_as(
        "SELECT id, url, tools, blocking, timeout_ms, secret_enc FROM agent_hooks
         WHERE agent_id = $1 AND event = $2 AND enabled ORDER BY created_at",
    )
    .bind(agent)
    .bind(event)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default();
    rows.into_iter()
        .filter(|(_, _, tools, ..)| match tool {
            Some(t) => tools.is_empty() || tools.iter().any(|p| glob(p, t)),
            None => true,
        })
        .filter_map(|(id, url, _, blocking, timeout_ms, enc)| {
            let secret = st.crypto.open_string(&enc).ok()?;
            Some(Hook { id, url, blocking, timeout_ms, secret })
        })
        .collect()
}

pub fn sign(secret: &str, timestamp: i64, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(format!("{timestamp}.{body}").as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// POST one event; the response body when the hook answered 2xx.
async fn deliver(st: &AppState, h: &Hook, event: &str, payload: &Value) -> Result<String, String> {
    let body = payload.to_string();
    let ts = chrono::Utc::now().timestamp();
    let res = HTTP
        .post(&h.url)
        .timeout(Duration::from_millis(h.timeout_ms.clamp(500, MAX_TIMEOUT_MS) as u64))
        .header("content-type", "application/json")
        .header("x-gx-event", event)
        .header("x-gx-delivery", Uuid::new_v4().to_string())
        .header("x-gx-timestamp", ts.to_string())
        .header("x-gx-signature", sign(&h.secret, ts, &body))
        .body(body)
        .send()
        .await;
    let (status, out) = match res {
        Ok(r) => {
            let code = r.status();
            let text = r.text().await.unwrap_or_default();
            if code.is_success() {
                (code.as_u16().to_string(), Ok(text))
            } else {
                (code.as_u16().to_string(), Err(format!("HTTP {code}")))
            }
        }
        Err(e) if e.is_timeout() => ("timeout".to_string(), Err("timed out".to_string())),
        Err(e) => ("error".to_string(), Err(e.to_string())),
    };
    let _ = sqlx::query("UPDATE agent_hooks SET last_status = $2, last_at = now() WHERE id = $1")
        .bind(h.id)
        .bind(&status)
        .execute(&st.db)
        .await;
    out
}

fn base(agent: &AgentRow, session: Uuid, event: &str) -> Value {
    json!({
        "event": event,
        "at": chrono::Utc::now(),
        "agent": { "id": agent.id, "name": agent.name },
        "session": { "id": session },
    })
}

/// Ask the before-tool hooks about a call. Blocking hooks run in order and the first
/// that denies (or fails) decides; the others are told without waiting.
pub async fn before_tool(st: &AppState, agent: &AgentRow, session: Uuid, call: (&str, &str, &Value)) -> Option<String> {
    let hooks = hooks_for(st, agent.id, "before_tool", Some(call.1)).await;
    if hooks.is_empty() {
        return None;
    }
    let mut payload = base(agent, session, "before_tool");
    payload["call"] = json!({ "id": call.0, "tool": call.1, "input": call.2 });
    let mut verdict = None;
    for h in hooks {
        if !h.blocking {
            let (st, payload) = (st.clone(), payload.clone());
            tokio::spawn(async move {
                let _ = deliver(&st, &h, "before_tool", &payload).await;
            });
            continue;
        }
        if verdict.is_some() {
            continue;
        }
        verdict = match deliver(st, &h, "before_tool", &payload).await {
            Err(e) => Some(format!("refused: the hook {} failed ({e}), and it must approve calls", h.url)),
            Ok(body) => {
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                match v.get("decision").and_then(Value::as_str) {
                    Some("deny") => Some(format!(
                        "refused by a hook: {}",
                        v.get("reason").and_then(Value::as_str).unwrap_or("no reason given")
                    )),
                    _ => None,
                }
            }
        };
    }
    verdict
}

/// Tell the after-tool hooks about a finished call, without waiting.
pub fn after_tool(
    st: &AppState,
    agent: &AgentRow,
    session: Uuid,
    call: (&str, &str, &Value),
    output: &str,
    is_error: bool,
    ms: i32,
) {
    let (st, agent, call) = (st.clone(), agent.clone(), (call.0.to_string(), call.1.to_string(), call.2.clone()));
    let output: String = output.chars().take(MAX_OUTPUT).collect();
    tokio::spawn(async move {
        let hooks = hooks_for(&st, agent.id, "after_tool", Some(&call.1)).await;
        if hooks.is_empty() {
            return;
        }
        let mut payload = base(&agent, session, "after_tool");
        payload["call"] = json!({ "id": call.0, "tool": call.1, "input": call.2 });
        payload["result"] = json!({ "output": output, "is_error": is_error, "duration_ms": ms });
        for h in hooks {
            let _ = deliver(&st, &h, "after_tool", &payload).await;
        }
    });
}

/// Tell the run-end hooks how a run ended, without waiting.
pub fn run_end(st: &AppState, session: Uuid, status: &str, error: Option<String>) {
    let (st, status) = (st.clone(), status.to_string());
    tokio::spawn(async move {
        let row: Option<(Uuid, String, Uuid, String, i64, i64)> = sqlx::query_as(
            "SELECT a.id, a.name, s.org_id, s.kind, s.input_tokens, s.output_tokens FROM sessions s JOIN agents a ON a.id = s.agent_id WHERE s.id = $1",
        )
        .bind(session)
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten();
        let Some((agent_id, agent_name, _, kind, input, output)) = row else { return };
        let hooks = hooks_for(&st, agent_id, "run_end", None).await;
        if hooks.is_empty() {
            return;
        }
        let result = super::load_history(&st, session)
            .await
            .ok()
            .and_then(|h| h.into_iter().rev().find(|(_, m)| m.role == gx_llm::Role::Assistant).map(|(_, m)| m.text()));
        let payload = json!({
            "event": "run_end",
            "at": chrono::Utc::now(),
            "agent": { "id": agent_id, "name": agent_name },
            "session": { "id": session, "kind": kind, "url": format!("{}/chat/{session}", st.cfg.public_url.trim_end_matches('/')) },
            "status": status, "error": error, "result": result,
            "usage": { "input_tokens": input, "output_tokens": output },
        });
        for h in hooks {
            let _ = deliver(&st, &h, "run_end", &payload).await;
        }
    });
}

/// Send a test event to one hook and report what happened.
pub async fn test(st: &AppState, hook: Uuid) -> Result<String, String> {
    let row: Option<(String, bool, i32, Vec<u8>, String, Uuid, String)> = sqlx::query_as(
        "SELECT h.url, h.blocking, h.timeout_ms, h.secret_enc, h.event, a.id, a.name FROM agent_hooks h
         JOIN agents a ON a.id = h.agent_id WHERE h.id = $1",
    )
    .bind(hook)
    .fetch_optional(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    let (url, blocking, timeout_ms, enc, event, agent_id, agent_name) = row.ok_or("no such hook")?;
    let secret = st.crypto.open_string(&enc).map_err(|e| e.to_string())?;
    let h = Hook { id: hook, url, blocking, timeout_ms, secret };
    let payload = json!({ "event": "ping", "hook_event": event, "at": chrono::Utc::now(), "agent": { "id": agent_id, "name": agent_name } });
    deliver(st, &h, "ping", &payload).await.map(|b| b.chars().take(500).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_is_hmac_of_timestamp_and_body() {
        // printf '1700000000.{"a":1}' | openssl dgst -sha256 -hmac secret
        assert_eq!(
            sign("secret", 1_700_000_000, r#"{"a":1}"#),
            "sha256=49f24e537407743fa4a0242bb63b94b9a47ee99cbbe071ccd8a22550ae411686"
        );
    }
}
