//! Channels that come from plugins. A plugin declares a channel (`channels` in its
//! manifest) with a bridge: an MCP server, run like the plugin's own servers (stdio on
//! the agent's default computer, or http from here), whose `${VAR}` placeholders are the
//! channel's settings. Genesis X talks to the service only through the bridge's tools:
//!
//! * `identify {}` → `{"name": "how people see the bot", "info": {…}}`. Called when the
//!   channel is added or its settings change; an error means the settings do not work.
//! * `poll {"cursor": string|null, "timeout": seconds, "groups": bool}` →
//!   `{"cursor": string|null, "messages": [{"key", "target", "user_id", "username",
//!   "display", "text", "group"}]}`. Waits up to `timeout` seconds for messages. With no
//!   cursor it starts from now. `key` names the conversation (one session each),
//!   `target` (any JSON) is where replies to it go, `group` marks rooms where several
//!   people talk; the bridge returns group messages only when the bot is addressed.
//! * `send {"target", "text"}` posts a reply, splitting it as the service needs.
//! * `send_file {"target", "name", "media_type", "data"}` (optional) posts a file given
//!   as base64.
//!
//! Polling and sending run as two bridge processes, so a reply never waits for a poll.
use super::{Channel, Inbound};
use crate::{
    plugins,
    runtime::{mcp::McpSet, plugins::Installed, plugins::PluginSet, tools::attached_vms},
    state::AppState,
    vmops,
};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Arc, time::Duration};
use uuid::Uuid;

/// Longest wait of one `poll` call.
const POLL_SECS: u64 = 25;
/// Largest file handed to a bridge.
pub const MAX_FILE: usize = 25 << 20;

/// A channel's bridge, ready to call.
pub struct Bridge {
    set: McpSet,
    agent: Uuid,
}

/// The settings of a plugin channel, from its sealed secrets.
fn vars(ch: &Channel) -> &HashMap<String, String> {
    &ch.secrets.vars
}

impl Bridge {
    /// Open the bridge of plugin `plugin`'s channel `channel` for `role` ("poll" or
    /// "send"), with the channel's settings `vars`.
    pub async fn open(
        st: &AppState,
        agent: Uuid,
        cid: Uuid,
        plugin: Uuid,
        channel: &str,
        vars: &HashMap<String, String>,
        role: &str,
    ) -> Result<Self, String> {
        let row: Option<(String, String, Value, Option<Vec<u8>>)> = sqlx::query_as(&format!(
            "SELECT name, digest, channels, env_enc FROM {} p WHERE p.id = $2",
            plugins::AGENT_PLUGINS
        ))
        .bind(agent)
        .bind(plugin)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| e.to_string())?;
        let (name, digest, channels, env) = row.ok_or("the plugin of this channel was removed")?;
        let config = channels
            .get(channel)
            .cloned()
            .ok_or_else(|| format!("plugin {name} no longer offers the channel {channel:?}"))?;
        // The plugin's install values, then the channel's own settings.
        let mut all: HashMap<String, String> =
            env.and_then(|e| st.crypto.open(&e).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        all.extend(vars.iter().map(|(k, v)| (k.clone(), v.clone())));
        // One process per channel, role, plugin version and settings: new settings start
        // a new bridge.
        let mut h = Sha256::new();
        h.update(cid.as_bytes());
        h.update(role.as_bytes());
        h.update(digest.as_bytes());
        let mut keys: Vec<_> = vars.iter().collect();
        keys.sort();
        h.update(serde_json::to_vec(&keys).unwrap_or_default());
        let id = Uuid::from_slice(&h.finalize()[..16]).unwrap_or_else(|_| Uuid::new_v4());
        let installed = Installed {
            id: plugin,
            name,
            digest,
            skills: Vec::new(),
            mcp: Default::default(),
            hooks: Vec::new(),
            env: all,
        };
        let set = McpSet::bridge(Arc::new(PluginSet::of(vec![installed])), 0, id, channel, &config)
            .ok_or("the channel's bridge is neither a stdio nor an http server")?;
        Ok(Bridge { set, agent })
    }

    /// Open the bridge of a loaded channel.
    pub async fn of(st: &AppState, ch: &Channel, role: &str) -> Result<Self, String> {
        let (plugin, channel) = ch.plugin.as_ref().ok_or("not a plugin channel")?;
        Self::open(st, ch.agent_id, ch.id, *plugin, channel, vars(ch), role).await
    }

    /// Call one of the bridge's tools on the agent's default computer.
    pub async fn call(&self, st: &AppState, tool: &str, args: Value) -> Result<Value, String> {
        let vm = default_vm(st, self.agent).await?;
        self.set.call_json(st, Some(&vm), tool, args).await
    }
}

/// The computer a stdio bridge runs on: the agent's default one.
async fn default_vm(st: &AppState, agent: Uuid) -> Result<vmops::Vm, String> {
    let vms = attached_vms(st, agent).await.map_err(|e| e.to_string())?;
    vms.into_iter().next().map(|a| a.vm).ok_or_else(|| {
        "the agent has no computer; a plugin channel's bridge runs on the agent's default computer".into()
    })
}

/// Ask the bridge who the bot is: `(name, info)`.
pub async fn identify(bridge: &Bridge, st: &AppState, fallback: &str) -> Result<(String, Value), String> {
    let me = bridge.call(st, "identify", json!({})).await?;
    let name = me["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(fallback).to_string();
    let info = me.get("info").filter(|i| i.is_object()).cloned().unwrap_or_else(|| json!({}));
    Ok((name, info))
}

pub async fn send(st: &AppState, ch: &Channel, target: &Value, text: &str) -> anyhow::Result<()> {
    let b = Bridge::of(st, ch, "send").await.map_err(anyhow::Error::msg)?;
    b.call(st, "send", json!({ "target": target, "text": text })).await.map_err(anyhow::Error::msg)?;
    Ok(())
}

pub async fn send_file(
    st: &AppState,
    ch: &Channel,
    target: &Value,
    name: &str,
    media_type: &str,
    data: Vec<u8>,
) -> anyhow::Result<()> {
    if data.len() > MAX_FILE {
        anyhow::bail!("the file is larger than {} MB", MAX_FILE >> 20);
    }
    let b = Bridge::of(st, ch, "send").await.map_err(anyhow::Error::msg)?;
    let data = base64::engine::general_purpose::STANDARD.encode(&data);
    b.call(st, "send_file", json!({ "target": target, "name": name, "media_type": media_type, "data": data }))
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

/// A message as the bridge returned it, or None when it lacks what a message needs.
fn message(m: &Value) -> Option<Inbound> {
    let s = |k: &str| m.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let key = s("key")?;
    let user_id = s("user_id")?;
    let text = s("text")?;
    let target = m.get("target").filter(|t| !t.is_null()).cloned()?;
    let username = s("username");
    let display = s("display").or_else(|| username.clone()).unwrap_or_else(|| user_id.clone());
    Some(Inbound {
        key: key.chars().take(500).collect(),
        target,
        user_id,
        username,
        display,
        text,
        group: m["group"].as_bool().unwrap_or(false),
    })
}

async fn set_error(st: &AppState, id: Uuid, e: &str) {
    let _ = sqlx::query("UPDATE agent_channels SET status = 'error', last_error = $2 WHERE id = $1")
        .bind(id)
        .bind(e)
        .execute(&st.db)
        .await;
}

/// Poll one channel's bridge until the channel is disabled, deleted or changed (then the
/// supervisor in [`super::spawn`] aborts this task and starts a new one).
pub async fn poll(st: AppState, id: Uuid) {
    let mut backoff = 2;
    let mut bridge: Option<Bridge> = None;
    loop {
        let ch = match super::load(&st, id).await {
            Ok(Some(ch)) => ch,
            _ => return,
        };
        if bridge.is_none() {
            match Bridge::of(&st, &ch, "poll").await {
                Ok(b) => bridge = Some(b),
                Err(e) => {
                    set_error(&st, id, &e).await;
                    tokio::time::sleep(Duration::from_secs(backoff)).await;
                    backoff = (backoff * 2).min(60);
                    continue;
                }
            }
        }
        let b = bridge.as_ref().expect("bridge");
        let cursor: Option<String> = sqlx::query_scalar("SELECT poll_cursor FROM agent_channels WHERE id = $1")
            .bind(id)
            .fetch_one(&st.db)
            .await
            .ok()
            .flatten();
        let started = tokio::time::Instant::now();
        let args = json!({ "cursor": cursor, "timeout": POLL_SECS, "groups": ch.groups });
        match b.call(&st, "poll", args).await {
            Ok(r) => {
                backoff = 2;
                let next = match &r["cursor"] {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    v => Some(v.to_string()),
                };
                let _ = sqlx::query(
                    "UPDATE agent_channels SET poll_cursor = $2, status = 'connected', last_error = NULL WHERE id = $1",
                )
                .bind(id)
                .bind(next.or(cursor))
                .execute(&st.db)
                .await;
                // Settings may have changed during the long poll (someone allowed).
                let ch = match super::load(&st, id).await {
                    Ok(Some(ch)) => ch,
                    _ => return,
                };
                let msgs = r["messages"].as_array().cloned().unwrap_or_default();
                let quiet = msgs.is_empty();
                for m in msgs.iter().filter_map(message) {
                    if m.group && !ch.groups {
                        continue;
                    }
                    if let Err(e) = super::inbound(&st, &ch, m).await {
                        tracing::warn!(channel = %id, "plugin channel message: {e:#}");
                    }
                }
                // A bridge that answers at once with nothing is not long-polling: pace it.
                if quiet && started.elapsed() < Duration::from_secs(1) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            Err(e) => {
                set_error(&st, id, &e).await;
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
            }
        }
    }
}

/// The channels the agent's enabled plugins (its organization's too) offer, with the settings each asks for.
pub async fn available(st: &AppState, agent: Uuid) -> anyhow::Result<Vec<Value>> {
    let rows: Vec<(Uuid, String, Value)> = sqlx::query_as(&format!(
        "SELECT id, name, channels FROM {} p WHERE enabled ORDER BY name",
        plugins::AGENT_PLUGINS
    ))
    .bind(agent)
    .fetch_all(&st.db)
    .await?;
    let mut out = Vec::new();
    for (pid, plugin, channels) in rows {
        for (name, c) in channels.as_object().into_iter().flatten() {
            let text = |k: &str| c.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            out.push(json!({
                "plugin_id": pid,
                "plugin": plugin,
                "channel": name,
                "title": text("title").unwrap_or(name),
                "description": text("description").unwrap_or(""),
                "allowed_hint": text("allowed_hint"),
                "allowed_placeholder": text("allowed_placeholder"),
                "open": c["open"].as_bool().unwrap_or(false),
                "fields": plugins::channel_fields(c),
            }));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages() {
        let m = message(&json!({
            "key": "!room:x", "target": { "room_id": "!room:x" }, "user_id": "@ann:x",
            "display": "Ann", "text": " hi ", "group": true
        }))
        .unwrap();
        assert_eq!((m.key.as_str(), m.user_id.as_str(), m.text.as_str(), m.group), ("!room:x", "@ann:x", "hi", true));
        // Without a display name, the username or the id stands in.
        let m = message(&json!({ "key": "k", "target": 1, "user_id": "u", "text": "t" })).unwrap();
        assert_eq!(m.display, "u");
        assert!(message(&json!({ "key": "k", "user_id": "u", "text": "t" })).is_none());
        assert!(message(&json!({ "key": "k", "target": 1, "user_id": "u", "text": "  " })).is_none());
    }
}
