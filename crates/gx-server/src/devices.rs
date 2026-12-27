//! People's own iPhones and iPads, connected through the Genesis X app. Each connection
//! belongs to one person in one organization and says which of the phone's data the
//! person lets agents use (calendar, reminders, location, contacts, Apple Music, health).
//! Agents working for that person reach it with the device tools
//! (`runtime::device`); calls are multiplexed over the connection and matched to
//! replies by id, as with nodes (`hub`).
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

/// What the phone's app may share, as it names them; `browser` is the browser extension's.
pub const SERVICES: &[&str] = &["calendar", "reminders", "location", "contacts", "music", "health", "browser"];

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    /// This connection, for the life of the socket.
    pub id: u64,
    #[serde(skip)]
    pub user: Uuid,
    #[serde(skip)]
    pub org: Uuid,
    /// "Yuchan's iPhone".
    pub name: String,
    /// "iPhone", "iPad".
    pub model: String,
    /// The services the person turned on for agents.
    pub services: Vec<String>,
    pub connected_at: chrono::DateTime<chrono::Utc>,
}

struct Conn {
    info: DeviceInfo,
    tx: mpsc::UnboundedSender<Value>,
}

#[derive(Default)]
struct Inner {
    conns: HashMap<u64, Conn>,
    /// Call id → the connection it went to and who waits for the reply.
    pending: HashMap<u64, (u64, oneshot::Sender<Result<Value, String>>)>,
}

#[derive(Default)]
pub struct DeviceHub {
    inner: Mutex<Inner>,
    next: AtomicU64,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CallError {
    /// None of the person's devices is connected in this organization.
    #[error("offline")]
    Offline,
    /// Connected, but this service is not turned on; carries the device's name.
    #[error("service is off on {0}")]
    Off(String),
    #[error("the device did not answer in time")]
    Timeout,
    #[error("{0}")]
    Remote(String),
}

impl DeviceHub {
    fn id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn register(&self, user: Uuid, org: Uuid, tx: mpsc::UnboundedSender<Value>) -> u64 {
        let id = self.id();
        let info = DeviceInfo {
            id,
            user,
            org,
            name: String::new(),
            model: String::new(),
            services: Vec::new(),
            connected_at: chrono::Utc::now(),
        };
        self.inner.lock().expect("device lock").conns.insert(id, Conn { info, tx });
        id
    }

    /// The device said who it is and what it shares (on connecting, and again when
    /// the person changes what it shares).
    pub fn hello(&self, conn: u64, name: &str, model: &str, services: Vec<String>) {
        if let Some(c) = self.inner.lock().expect("device lock").conns.get_mut(&conn) {
            c.info.name = name.chars().take(80).collect();
            c.info.model = model.chars().take(40).collect();
            c.info.services = services.into_iter().filter(|s| SERVICES.contains(&s.as_str())).collect();
        }
    }

    pub fn unregister(&self, conn: u64) {
        let mut g = self.inner.lock().expect("device lock");
        g.conns.remove(&conn);
        let dead: Vec<u64> = g.pending.iter().filter(|(_, (c, _))| *c == conn).map(|(k, _)| *k).collect();
        for k in dead {
            if let Some((_, tx)) = g.pending.remove(&k) {
                let _ = tx.send(Err("the device disconnected before it answered".into()));
            }
        }
    }

    /// The person's devices connected in this organization, newest first.
    pub fn list(&self, user: Uuid, org: Uuid) -> Vec<DeviceInfo> {
        let g = self.inner.lock().expect("device lock");
        let mut v: Vec<DeviceInfo> =
            g.conns.values().filter(|c| c.info.user == user && c.info.org == org).map(|c| c.info.clone()).collect();
        v.sort_by_key(|d| std::cmp::Reverse(d.id));
        v
    }

    /// A reply from a device. Only the connection the call went to may answer it.
    pub fn resolve(&self, conn: u64, call: u64, result: Result<Value, String>) {
        let mut g = self.inner.lock().expect("device lock");
        if g.pending.get(&call).is_some_and(|(c, _)| *c == conn) {
            if let Some((_, tx)) = g.pending.remove(&call) {
                let _ = tx.send(result);
            }
        }
    }

    /// Runs `action` of `service` on the person's newest device that shares it, and
    /// returns that device's name with the result.
    pub async fn call(
        &self,
        user: Uuid,
        org: Uuid,
        service: &str,
        action: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<(String, Value), CallError> {
        self.call_on(user, org, None, service, action, args, timeout).await
    }

    /// As `call`, on the device named `on` when given.
    #[allow(clippy::too_many_arguments)]
    pub async fn call_on(
        &self,
        user: Uuid,
        org: Uuid,
        on: Option<&str>,
        service: &str,
        action: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<(String, Value), CallError> {
        let call = self.id();
        let (tx, rx) = oneshot::channel();
        let name = {
            let mut g = self.inner.lock().expect("device lock");
            let mine: Vec<&Conn> = g
                .conns
                .values()
                .filter(|c| c.info.user == user && c.info.org == org)
                .filter(|c| on.is_none_or(|n| c.info.name.eq_ignore_ascii_case(n)))
                .collect();
            let Some(c) =
                mine.iter().filter(|c| c.info.services.iter().any(|s| s == service)).max_by_key(|c| c.info.id)
            else {
                return Err(match mine.iter().max_by_key(|c| c.info.id) {
                    Some(c) => CallError::Off(c.info.name.clone()),
                    None => CallError::Offline,
                });
            };
            let msg = json!({ "type": "call", "id": call, "service": service, "action": action, "args": args });
            if c.tx.send(msg).is_err() {
                return Err(CallError::Offline);
            }
            let (conn, name) = (c.info.id, c.info.name.clone());
            g.pending.insert(call, (conn, tx));
            name
        };
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok((name, v)),
            Ok(Ok(Err(e))) => Err(CallError::Remote(e)),
            Ok(Err(_)) => Err(CallError::Offline),
            Err(_) => {
                self.inner.lock().expect("device lock").pending.remove(&call);
                Err(CallError::Timeout)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn calls_reach_the_newest_device_that_shares_the_service() {
        let hub = std::sync::Arc::new(DeviceHub::default());
        let (user, org, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let t = Duration::from_secs(2);

        assert_eq!(hub.call(user, org, "calendar", "list_events", json!({}), t).await, Err(CallError::Offline));

        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let ipad = hub.register(user, org, tx1);
        hub.hello(ipad, "iPad", "iPad", vec!["calendar".into(), "bogus".into()]);
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let phone = hub.register(user, org, tx2);
        hub.hello(phone, "iPhone", "iPhone", vec!["health".into()]);
        assert_eq!(hub.list(user, org).len(), 2);
        assert_eq!(hub.list(user, org)[1].services, vec!["calendar".to_string()]);
        assert!(hub.list(user, other).is_empty());

        // Contacts are on nowhere: the newest device is named.
        assert_eq!(hub.call(user, org, "contacts", "search", json!({}), t).await, Err(CallError::Off("iPhone".into())));
        assert_eq!(hub.call_on(user, org, Some("Mac"), "health", "x", json!({}), t).await, Err(CallError::Offline));
        // Another organization's agents see none of them.
        assert_eq!(hub.call(user, other, "calendar", "x", json!({}), t).await, Err(CallError::Offline));

        let h = hub.clone();
        let task = tokio::spawn(async move { h.call(user, org, "calendar", "list_events", json!({"a": 1}), t).await });
        let msg = rx1.recv().await.unwrap();
        assert_eq!(msg["service"], "calendar");
        assert_eq!(msg["args"]["a"], 1);
        let id = msg["id"].as_u64().unwrap();
        // Another connection cannot answer it.
        hub.resolve(phone, id, Ok(json!("forged")));
        hub.resolve(ipad, id, Ok(json!({"events": []})));
        assert_eq!(task.await.unwrap(), Ok(("iPad".into(), json!({"events": []}))));
        assert!(rx2.try_recv().is_err());

        // A device that goes away fails its calls at once.
        let h = hub.clone();
        let task = tokio::spawn(async move { h.call(user, org, "health", "summary", json!({}), t).await });
        rx2.recv().await.unwrap();
        hub.unregister(phone);
        assert!(matches!(task.await.unwrap(), Err(CallError::Remote(_))));
    }
}
