//! The Genesis X app on a person's iPhone or iPad, connected so that agents working for
//! that person can use the calendar, reminders, location, contacts, Apple Music and
//! health data the person shares (see `devices` and `runtime::device`).
//!
//! The browser extension connects the same way and shares its tabs (`runtime::user_browser`).
//!
//! The app opens `GET /api/orgs/{org}/devices/connect` and sends
//! `{"type":"hello","name":…,"model":…,"services":[…]}` first, and again whenever the
//! person changes what it shares. The server sends
//! `{"type":"call","id":N,"service":…,"action":…,"args":{…}}`; the app answers
//! `{"type":"result","id":N,"result":…}` or `{"type":"result","id":N,"error":"…"}`.
use crate::{auth::Actor, error::ApiResult, rbac::org_access, state::AppState};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    response::Response,
    Json,
};
use serde_json::Value;
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

/// `GET /api/orgs/{org}/devices`: the caller's devices connected in this organization.
pub async fn list(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
) -> ApiResult<Json<Vec<crate::devices::DeviceInfo>>> {
    org_access(&st.db, &actor, org).await?;
    Ok(Json(st.devices.list(actor.user_id, org)))
}

/// `GET /api/orgs/{org}/devices/connect`: the app's connection (WebSocket).
pub async fn connect(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    org_access(&st.db, &actor, org).await?;
    let user = actor.user_id;
    Ok(ws.protocols([crate::auth::WS_PROTOCOL]).max_message_size(8 << 20).on_upgrade(move |socket| serve(st, socket, user, org)))
}

/// Keeps the connection open; the app answers WebSocket pings on its own.
const PING: Duration = Duration::from_secs(25);

async fn serve(st: AppState, mut ws: WebSocket, user: Uuid, org: Uuid) {
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let conn = st.devices.register(user, org, tx);
    let mut ping = tokio::time::interval(PING);
    ping.tick().await;
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(v) => if ws.send(Message::Text(v.to_string().into())).await.is_err() { break },
                None => break,
            },
            _ = ping.tick() => if ws.send(Message::Ping(Default::default())).await.is_err() { break },
            msg = ws.recv() => match msg {
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(t.as_str()).unwrap_or_default();
                    match v["type"].as_str() {
                        Some("hello") => {
                            let services = v["services"]
                                .as_array()
                                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                                .unwrap_or_default();
                            st.devices.hello(
                                conn,
                                v["name"].as_str().unwrap_or("iPhone"),
                                v["model"].as_str().unwrap_or(""),
                                services,
                            );
                        }
                        Some("result") => {
                            if let Some(id) = v["id"].as_u64() {
                                let result = match v.get("error").and_then(Value::as_str) {
                                    Some(e) => Err(e.to_string()),
                                    None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                                };
                                st.devices.resolve(conn, id, result);
                            }
                        }
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
    st.devices.unregister(conn);
}
