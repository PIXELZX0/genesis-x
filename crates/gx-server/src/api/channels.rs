//! An agent's channels (Telegram, Slack, and those its plugins offer): see `crate::channels`.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    channels::{self, plugin, slack, telegram, Secrets},
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

fn clean(list: Vec<String>) -> ApiResult<Vec<String>> {
    let out: Vec<String> = list.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if out.len() > 200 || out.iter().any(|s| s.len() > 100) {
        return Err(bad("list up to 200 people"));
    }
    Ok(out)
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    agent_id: Uuid,
    agent_name: String,
    kind: String,
    name: String,
    allowed: Vec<String>,
    groups: bool,
    enabled: bool,
    status: Option<String>,
    last_error: Option<String>,
    last_event_at: Option<chrono::DateTime<chrono::Utc>>,
    conversations: i64,
    service: String,
    plugin_id: Option<Uuid>,
    plugin_channel: Option<String>,
    plugin_name: Option<String>,
    config: Option<Value>,
    plugin_enabled: Option<bool>,
    secrets_enc: Vec<u8>,
}

/// The channels of `agents` as the panel shows them, with the agent each belongs to.
async fn channel_rows(st: &AppState, agents: &[Uuid]) -> ApiResult<Vec<Value>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT c.id, c.agent_id, a.name AS agent_name, c.kind, c.name, c.allowed, c.groups, c.enabled, c.status,
                c.last_error, c.last_event_at,
                (SELECT COUNT(*) FROM channel_threads t WHERE t.channel_id = c.id) AS conversations, {} AS service,
                c.plugin_id, c.plugin_channel, p.name AS plugin_name, p.channels -> c.plugin_channel AS config,
                p.enabled AS plugin_enabled, c.secrets_enc
         FROM agent_channels c JOIN agents a ON a.id = c.agent_id LEFT JOIN agent_plugins p ON p.id = c.plugin_id
         WHERE c.agent_id = ANY($1) ORDER BY c.created_at",
        channels::SERVICE_SQL
    ))
    .bind(agents)
    .fetch_all(&st.db)
    .await?;
    let base = st.cfg.public_url.trim_end_matches('/').to_string();
    let mut out = Vec::new();
    for r in rows {
        let Row {
            id: cid,
            agent_id,
            agent_name,
            kind,
            name,
            allowed,
            groups,
            enabled,
            status,
            last_error: error,
            last_event_at: at,
            conversations: threads,
            service,
            plugin_id: pid,
            plugin_channel: pch,
            plugin_name: pname,
            config,
            plugin_enabled: pon,
            secrets_enc: enc,
        } = r;
        // A plugin channel's settings: values of the fields that are not secret.
        let settings = config.as_ref().map(|c| {
            let vars = st
                .crypto
                .open(&enc)
                .ok()
                .and_then(|b| serde_json::from_slice::<Secrets>(&b).ok())
                .map(|s| s.vars)
                .unwrap_or_default();
            crate::plugins::channel_fields(c)
                .into_iter()
                .map(|f| {
                    let n = f["name"].as_str().unwrap_or("");
                    let set = vars.get(n).is_some_and(|v| !v.is_empty());
                    let value = if f["secret"].as_bool() == Some(true) { None } else { vars.get(n).cloned() };
                    json!({ "name": n, "set": set, "value": value })
                })
                .collect::<Vec<_>>()
        });
        out.push(json!({
            "id": cid, "kind": kind, "name": name, "service": service, "allowed": allowed, "groups": groups, "enabled": enabled,
            "agent": { "id": agent_id, "name": agent_name },
            // A plugin channel that answers anyone when nobody is listed.
            "open": config.as_ref().and_then(|c| c["open"].as_bool()).unwrap_or(false),
            "status": if pid.is_some() && pon == Some(false) { Some("plugin_off".to_string()) } else { status },
            "last_error": error, "last_event_at": at, "conversations": threads,
            "request_url": (kind == "slack").then(|| format!("{base}/api/channels/{cid}/slack")),
            "plugin": pid.map(|p| json!({ "id": p, "name": pname, "channel": pch, "missing": config.is_none() })),
            "settings": settings,
        }));
    }
    Ok(out)
}

/// People who wrote to one of the channels of `agents` but may not talk to them.
async fn refused_rows(st: &AppState, agents: &[Uuid]) -> ApiResult<Vec<Value>> {
    let refused: Vec<(Uuid, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT r.channel_id, r.user_key, r.display, r.at FROM channel_refused r JOIN agent_channels c ON c.id = r.channel_id
         WHERE c.agent_id = ANY($1) ORDER BY r.at DESC LIMIT 50",
    )
    .bind(agents)
    .fetch_all(&st.db)
    .await?;
    Ok(refused
        .into_iter()
        .map(|(cid, key, display, at)| json!({ "channel_id": cid, "user_key": key, "display": display, "at": at }))
        .collect())
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    agents::load(&st, &actor, id).await?;
    let available = plugin::available(&st, id).await.map_err(AppError::Internal)?;
    Ok(Json(json!({
        "channels": channel_rows(&st, &[id]).await?,
        "available": available,
        "refused": refused_rows(&st, &[id]).await?,
    })))
}

/// Every channel of the organization's agents the person can see, with the agents
/// each could be given to: any agent they manage, and for a plugin channel only those
/// that have the same plugin with that channel installed.
pub async fn org_list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let teams: Vec<Uuid> = acc.teams.keys().copied().collect();
    let agents: Vec<(Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, team_id, created_by FROM agents WHERE org_id = $1 AND ($2 OR team_id IS NULL OR team_id = ANY($3))",
    )
    .bind(org)
    .bind(acc.is_admin())
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<Uuid> = agents.iter().map(|a| a.0).collect();
    let managed: Vec<Uuid> = agents.iter().filter(|a| acc.can_manage(a.1, a.2)).map(|a| a.0).collect();
    // (agent, plugin name, channel) for the plugin channels the managed agents could run.
    let offers: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT p.agent_id, p.name, k FROM agent_plugins p, jsonb_object_keys(p.channels) k WHERE p.agent_id = ANY($1)",
    )
    .bind(&managed)
    .fetch_all(&st.db)
    .await?;
    let mut out = channel_rows(&st, &ids).await?;
    for c in &mut out {
        let owner: Uuid = serde_json::from_value(c["agent"]["id"].clone()).unwrap_or_default();
        c["can_manage"] = json!(managed.contains(&owner));
        c["movable_to"] = match c["plugin"].as_object() {
            Some(p) => {
                let (name, channel) = (p["name"].as_str().unwrap_or(""), p["channel"].as_str().unwrap_or(""));
                json!(offers.iter().filter(|o| o.1 == name && o.2 == channel).map(|o| o.0).collect::<Vec<_>>())
            }
            None => json!(managed),
        };
    }
    Ok(Json(json!({ "channels": out, "refused": refused_rows(&st, &ids).await? })))
}

#[derive(Deserialize)]
pub struct AssignBody {
    agent_id: Uuid,
}

/// Give a channel to another agent. Its conversations start over with that agent; the
/// earlier ones stay in the first agent's history. A plugin channel moves to the same
/// plugin installed on the other agent.
pub async fn assign(
    State(st): State<AppState>,
    actor: Actor,
    Path(cid): Path<Uuid>,
    Json(b): Json<AssignBody>,
) -> ApiResult<Json<Value>> {
    let row: Option<(Uuid, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT c.agent_id, c.name, p.name, c.plugin_channel FROM agent_channels c
         LEFT JOIN agent_plugins p ON p.id = c.plugin_id WHERE c.id = $1",
    )
    .bind(cid)
    .fetch_optional(&st.db)
    .await?;
    let (from, name, plugin_name, plugin_channel) = row.ok_or_else(|| AppError::NotFound("channel".into()))?;
    let (a, acc) = agents::load(&st, &actor, from).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    if b.agent_id == from {
        return Ok(Json(json!({ "ok": true })));
    }
    let (to, to_acc) = agents::load(&st, &actor, b.agent_id).await?;
    if to.org_id != a.org_id {
        return Err(AppError::NotFound("agent".into()));
    }
    to_acc.require_manage(to.team_id, to.created_by)?;
    let plugin = match (&plugin_name, &plugin_channel) {
        (Some(pname), Some(channel)) => {
            let pid: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM agent_plugins WHERE agent_id = $1 AND name = $2 AND channels ? $3 ORDER BY enabled DESC LIMIT 1",
            )
            .bind(to.id)
            .bind(pname)
            .bind(channel)
            .fetch_optional(&st.db)
            .await?;
            Some(pid.ok_or_else(|| {
                bad(format!(
                    "{} has no {pname} plugin with the {channel} channel; install it on that agent first",
                    to.name
                ))
            })?)
        }
        _ => None,
    };
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "UPDATE agent_channels SET agent_id = $2, plugin_id = COALESCE($3, plugin_id), updated_at = now() WHERE id = $1",
    )
    .bind(cid)
    .bind(to.id)
    .bind(plugin)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM channel_threads WHERE channel_id = $1").bind(cid).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(&actor),
        "agent.channel.assign",
        &format!("{name} · {} → {}", a.name, to.name),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ChannelBody {
    kind: Option<String>,
    bot_token: Option<String>,
    signing_secret: Option<String>,
    allowed: Option<Vec<String>>,
    groups: Option<bool>,
    enabled: Option<bool>,
    /// For a plugin channel: the installed plugin, its channel, and the channel's settings.
    plugin_id: Option<Uuid>,
    channel: Option<String>,
    vars: Option<HashMap<String, String>>,
}

/// The settings a plugin channel takes, from the plugin's declaration.
async fn plugin_channel(st: &AppState, agent: Uuid, pid: Uuid, channel: &str) -> ApiResult<(String, Value)> {
    let row: Option<(String, Value)> = sqlx::query_as(
        "SELECT name, channels -> $3 FROM agent_plugins WHERE id = $1 AND agent_id = $2 AND channels ? $3",
    )
    .bind(pid)
    .bind(agent)
    .bind(channel)
    .fetch_optional(&st.db)
    .await?;
    row.ok_or_else(|| bad("the agent has no plugin with that channel"))
}

/// Merge submitted settings into `vars`: a non-empty value sets one, others keep what
/// was there. Only the channel's own fields are kept; required ones must be set.
fn merge_vars(
    mut vars: HashMap<String, String>,
    changes: HashMap<String, String>,
    config: &Value,
) -> ApiResult<HashMap<String, String>> {
    for (k, v) in changes {
        let v = v.trim();
        if !v.is_empty() {
            if v.len() > 4000 {
                return Err(bad(format!("{k} is too long")));
            }
            vars.insert(k, v.to_string());
        }
    }
    let fields = crate::plugins::channel_fields(config);
    vars.retain(|k, _| fields.iter().any(|f| f["name"] == k.as_str()));
    for f in &fields {
        let n = f["name"].as_str().unwrap_or("");
        if f["required"].as_bool() == Some(true) && !vars.contains_key(n) {
            return Err(bad(format!("{} is required", f["label"].as_str().unwrap_or(n))));
        }
    }
    Ok(vars)
}

/// Ask a plugin channel's bridge who the bot is.
async fn identify_plugin(
    st: &AppState,
    agent: Uuid,
    cid: Uuid,
    pid: Uuid,
    channel: &str,
    config: &Value,
    vars: &HashMap<String, String>,
) -> ApiResult<(String, Value)> {
    let title = config["title"].as_str().unwrap_or(channel);
    let fail = |e: String| bad(format!("{title} did not accept the settings: {e}"));
    let bridge = plugin::Bridge::open(st, agent, cid, pid, channel, vars, "send").await.map_err(fail)?;
    plugin::identify(&bridge, st, title).await.map_err(fail)
}

/// Ask the service who the bot is: proves the token works.
async fn identify(kind: &str, s: &Secrets) -> ApiResult<(String, Value)> {
    let fail = |e: anyhow::Error| bad(format!("the token did not work: {e:#}"));
    match kind {
        "telegram" => {
            let me = telegram::get_me(&s.bot_token).await.map_err(fail)?;
            Ok((format!("@{}", me["username"].as_str().unwrap_or("bot")), me))
        }
        _ => {
            if s.signing_secret.as_deref().is_none_or(|x| x.trim().is_empty()) {
                return Err(bad("a Slack channel needs the app's signing secret"));
            }
            let me = slack::auth_test(&s.bot_token).await.map_err(fail)?;
            Ok((format!("{} · @{}", me["team"].as_str().unwrap_or("Slack"), me["user"].as_str().unwrap_or("bot")), me))
        }
    }
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let kind = b.kind.unwrap_or_default();
    if !channels::KINDS.contains(&kind.as_str()) {
        return Err(bad("kind must be telegram, slack or plugin"));
    }
    let cid = Uuid::new_v4();
    let (secrets, name, info, plugin) = if kind == "plugin" {
        let (pid, channel) =
            b.plugin_id.zip(b.channel).ok_or_else(|| bad("a plugin channel needs plugin_id and channel"))?;
        let (_, config) = plugin_channel(&st, id, pid, &channel).await?;
        let vars = merge_vars(HashMap::new(), b.vars.unwrap_or_default(), &config)?;
        let (name, info) = identify_plugin(&st, id, cid, pid, &channel, &config, &vars).await?;
        (Secrets { vars, ..Default::default() }, name, info, Some((pid, channel)))
    } else {
        let secrets = Secrets {
            bot_token: b.bot_token.unwrap_or_default().trim().to_string(),
            signing_secret: b.signing_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            ..Default::default()
        };
        if secrets.bot_token.is_empty() {
            return Err(bad("the bot token is required"));
        }
        let (name, info) = identify(&kind, &secrets).await?;
        (secrets, name, info, None)
    };
    let (pid, pch) = plugin.unzip();
    sqlx::query(
        "INSERT INTO agent_channels (id, agent_id, kind, name, secrets_enc, allowed, groups, info, status, created_by,
                                     plugin_id, plugin_channel)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(cid)
    .bind(id)
    .bind(&kind)
    .bind(&name)
    .bind(st.crypto.seal(&serde_json::to_vec(&secrets).map_err(|e| AppError::Internal(e.into()))?))
    .bind(clean(b.allowed.unwrap_or_default())?)
    .bind(b.groups.unwrap_or(true))
    .bind(&info)
    .bind(if kind == "slack" { "waiting" } else { "starting" })
    .bind(actor.user_id)
    .bind(pid)
    .bind(pch)
    .execute(&st.db)
    .await?;
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(&actor),
        "agent.channel.add",
        &format!("{} · {kind} · {name}", a.name),
    )
    .await;
    let base = st.cfg.public_url.trim_end_matches('/');
    Ok(Json(
        json!({ "id": cid, "name": name, "request_url": (kind == "slack").then(|| format!("{base}/api/channels/{cid}/slack")) }),
    ))
}

type Owned = (String, String, Vec<u8>, Vec<String>, Option<Uuid>, Option<String>);

async fn owned(st: &AppState, agent: Uuid, cid: Uuid) -> ApiResult<Owned> {
    sqlx::query_as(
        "SELECT kind, name, secrets_enc, allowed, plugin_id, plugin_channel FROM agent_channels WHERE id = $1 AND agent_id = $2",
    )
        .bind(cid)
        .bind(agent)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("channel".into()))
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): Path<(Uuid, Uuid)>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let (kind, mut name, enc, _, pid, pch) = owned(&st, id, cid).await?;
    let mut secrets: Secrets =
        serde_json::from_slice(&st.crypto.open(&enc)?).map_err(|e| AppError::Internal(e.into()))?;
    let mut info = None;
    if let (Some(pid), Some(channel), Some(changes)) =
        (pid, pch, b.vars.filter(|v| v.values().any(|x| !x.trim().is_empty())))
    {
        let (_, config) = plugin_channel(&st, id, pid, &channel).await?;
        let vars = merge_vars(secrets.vars.clone(), changes, &config)?;
        let (n, i) = identify_plugin(&st, id, cid, pid, &channel, &config, &vars).await?;
        secrets.vars = vars;
        name = n;
        info = Some(i);
        // Another account or server: the old position in its stream means nothing.
        sqlx::query("UPDATE agent_channels SET poll_cursor = NULL WHERE id = $1").bind(cid).execute(&st.db).await?;
    } else if kind != "plugin"
        && (b.bot_token.as_deref().is_some_and(|t| !t.trim().is_empty())
            || b.signing_secret.as_deref().is_some_and(|t| !t.trim().is_empty()))
    {
        if let Some(t) = b.bot_token.filter(|t| !t.trim().is_empty()) {
            secrets.bot_token = t.trim().to_string();
        }
        if let Some(s) = b.signing_secret.filter(|t| !t.trim().is_empty()) {
            secrets.signing_secret = Some(s.trim().to_string());
        }
        let (n, i) = identify(&kind, &secrets).await?;
        name = n;
        info = Some(i);
    }
    sqlx::query(
        "UPDATE agent_channels SET name = $3, secrets_enc = $4, allowed = COALESCE($5, allowed), groups = COALESCE($6, groups),
                enabled = COALESCE($7, enabled), info = COALESCE($8, info), updated_at = now()
         WHERE id = $1 AND agent_id = $2",
    )
    .bind(cid)
    .bind(id)
    .bind(&name)
    .bind(st.crypto.seal(&serde_json::to_vec(&secrets).map_err(|e| AppError::Internal(e.into()))?))
    .bind(b.allowed.map(clean).transpose()?)
    .bind(b.groups)
    .bind(b.enabled)
    .bind(info)
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.channel.update", &format!("{} · {name}", a.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let (_, name, _, _, _, _) = owned(&st, id, cid).await?;
    sqlx::query("DELETE FROM agent_channels WHERE id = $1").bind(cid).execute(&st.db).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.channel.delete", &format!("{} · {name}", a.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PersonBody {
    user_key: String,
}

/// Let someone who was refused talk to the agent.
pub async fn allow(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): Path<(Uuid, Uuid)>,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let (_, name, _, mut allowed, _, _) = owned(&st, id, cid).await?;
    let key = b.user_key.trim().to_string();
    if key.is_empty() {
        return Err(bad("who?"));
    }
    if !allowed.contains(&key) {
        allowed.push(key.clone());
    }
    sqlx::query("UPDATE agent_channels SET allowed = $2 WHERE id = $1")
        .bind(cid)
        .bind(clean(allowed)?)
        .execute(&st.db)
        .await?;
    sqlx::query("DELETE FROM channel_refused WHERE channel_id = $1 AND user_key = $2")
        .bind(cid)
        .bind(&key)
        .execute(&st.db)
        .await?;
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(&actor),
        "agent.channel.allow",
        &format!("{} · {name} · {key}", a.name),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn dismiss(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): Path<(Uuid, Uuid)>,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    owned(&st, id, cid).await?;
    sqlx::query("DELETE FROM channel_refused WHERE channel_id = $1 AND user_key = $2")
        .bind(cid)
        .bind(&b.user_key)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}
