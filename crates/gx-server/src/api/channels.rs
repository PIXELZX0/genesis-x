//! Accounts (called channels inside the server): the organization's Telegram and Slack
//! bots, and the accounts agents' plugins offer, each attached to at most one agent.
//! See `crate::channels`.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    channels::{self, plugin, slack, telegram, Secrets},
    error::{bad, forbidden, ApiResult, AppError},
    rbac::{org_access, Access, Perm, Res},
    runtime::tools::AgentRow,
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
    agent_id: Option<Uuid>,
    agent_name: Option<String>,
    kind: String,
    name: String,
    allowed: Vec<String>,
    everyone: bool,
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
    created_by: Option<Uuid>,
}

/// The accounts of `org` attached to one of `agents`, and with `unattached` those
/// attached to none, as the panel shows them.
async fn channel_rows(st: &AppState, org: Uuid, agents: &[Uuid], unattached: bool) -> ApiResult<Vec<Value>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT c.id, c.agent_id, a.name AS agent_name, c.kind, c.name, c.allowed, c.everyone, c.groups, c.enabled, c.status,
                c.last_error, c.last_event_at,
                (SELECT COUNT(*) FROM channel_threads t WHERE t.channel_id = c.id) AS conversations, {} AS service,
                c.plugin_id, c.plugin_channel, p.name AS plugin_name, p.channels -> c.plugin_channel AS config,
                p.enabled AS plugin_enabled, c.secrets_enc, c.created_by
         FROM agent_channels c LEFT JOIN agents a ON a.id = c.agent_id LEFT JOIN agent_plugins p ON p.id = c.plugin_id
         WHERE c.org_id = $1 AND (c.agent_id = ANY($2) OR ($3 AND c.agent_id IS NULL)) ORDER BY c.created_at",
        channels::SERVICE_SQL
    ))
    .bind(org)
    .bind(agents)
    .bind(unattached)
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
            everyone,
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
            created_by,
        } = r;
        // A plugin account's settings: values of the fields that are not secret.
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
        let status = if agent_id.is_none() {
            Some("unattached".to_string())
        } else if pid.is_some() && pon == Some(false) {
            Some("plugin_off".to_string())
        } else {
            status
        };
        out.push(json!({
            "id": cid, "kind": kind, "name": name, "service": service, "allowed": allowed, "everyone": everyone, "groups": groups, "enabled": enabled,
            "agent": agent_id.map(|id| json!({ "id": id, "name": agent_name })),
            "created_by": created_by,
            // A plugin account that answers anyone when nobody is listed.
            "open": config.as_ref().and_then(|c| c["open"].as_bool()).unwrap_or(false),
            "status": status,
            "last_error": error, "last_event_at": at, "conversations": threads,
            "request_url": (kind == "slack").then(|| format!("{base}/api/channels/{cid}/slack")),
            "plugin": pid.map(|p| json!({ "id": p, "name": pname, "channel": pch, "missing": config.is_none() })),
            "settings": settings,
        }));
    }
    Ok(out)
}

/// People who wrote to one of the accounts (see [`channel_rows`]) but may not talk to it.
async fn refused_rows(st: &AppState, org: Uuid, agents: &[Uuid], unattached: bool) -> ApiResult<Vec<Value>> {
    let refused: Vec<(Uuid, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT r.channel_id, r.user_key, r.display, r.at FROM channel_refused r JOIN agent_channels c ON c.id = r.channel_id
         WHERE c.org_id = $1 AND (c.agent_id = ANY($2) OR ($3 AND c.agent_id IS NULL)) ORDER BY r.at DESC LIMIT 50",
    )
    .bind(org)
    .bind(agents)
    .bind(unattached)
    .fetch_all(&st.db)
    .await?;
    Ok(refused
        .into_iter()
        .map(|(cid, key, display, at)| json!({ "channel_id": cid, "user_key": key, "display": display, "at": at }))
        .collect())
}

/// Who may change an account: whoever manages its agent; with no agent, the
/// organization's admins and the person who added it.
fn may_manage(acc: &Access, agent: Option<&AgentRow>, created_by: Option<Uuid>) -> bool {
    match agent {
        Some(a) => acc.can_manage(Res::Agents, a.team_id, a.created_by),
        None => acc.all(Res::Agents) || created_by == Some(acc.user_id),
    }
}

/// An account as the routes that change it need it.
#[derive(sqlx::FromRow)]
struct Account {
    id: Uuid,
    org_id: Uuid,
    agent_id: Option<Uuid>,
    kind: String,
    name: String,
    secrets_enc: Vec<u8>,
    allowed: Vec<String>,
    plugin_id: Option<Uuid>,
    plugin_channel: Option<String>,
    created_by: Option<Uuid>,
}

/// An account the person may manage, with its agent. `of`: the agent in the route,
/// which the account must be attached to.
async fn managed(
    st: &AppState,
    actor: &Actor,
    cid: Uuid,
    of: Option<Uuid>,
) -> ApiResult<(Account, Option<AgentRow>, Access)> {
    let c: Account = sqlx::query_as(
        "SELECT id, org_id, agent_id, kind, name, secrets_enc, allowed, plugin_id, plugin_channel, created_by
         FROM agent_channels WHERE id = $1",
    )
    .bind(cid)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("account".into()))?;
    if of.is_some() && of != c.agent_id {
        return Err(AppError::NotFound("account".into()));
    }
    let (agent, acc) = match c.agent_id {
        Some(id) => {
            let (a, acc) = agents::load(st, actor, id).await?;
            (Some(a), acc)
        }
        None => (None, org_access(&st.db, actor, c.org_id).await?),
    };
    if !may_manage(&acc, agent.as_ref(), c.created_by) {
        return Err(forbidden());
    }
    Ok((c, agent, acc))
}

/// How the audit log names an account's agent.
fn agent_label(a: &Option<AgentRow>) -> &str {
    a.as_ref().map_or("not attached", |a| a.name.as_str())
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, _) = agents::load(&st, &actor, id).await?;
    let available = plugin::available(&st, id).await.map_err(AppError::Internal)?;
    Ok(Json(json!({
        "channels": channel_rows(&st, a.org_id, &[id], false).await?,
        "available": available,
        "refused": refused_rows(&st, a.org_id, &[id], false).await?,
    })))
}

/// Every account of the organization the person can see: those of the agents they
/// can see, and those attached to no agent. Each comes with the agents it could be
/// attached to: any agent they manage, and for a plugin's account only those that have
/// the same plugin with that account type installed.
pub async fn org_list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let teams: Vec<Uuid> = acc.teams.keys().copied().collect();
    let agents: Vec<(Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, team_id, created_by FROM agents WHERE org_id = $1 AND ($2 OR team_id IS NULL OR team_id = ANY($3))",
    )
    .bind(org)
    .bind(acc.all(Res::Agents))
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<Uuid> = agents.iter().map(|a| a.0).collect();
    let managed: Vec<Uuid> = agents.iter().filter(|a| acc.can_manage(Res::Agents, a.1, a.2)).map(|a| a.0).collect();
    // (agent, plugin name, channel) for the plugin accounts the managed agents could run.
    let offers: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT DISTINCT a.id, p.name, k FROM agents a
           JOIN agent_plugins p ON p.agent_id = a.id OR (p.agent_id IS NULL AND p.org_id = a.org_id),
           jsonb_object_keys(p.channels) k
         WHERE a.id = ANY($1)",
    )
    .bind(&managed)
    .fetch_all(&st.db)
    .await?;
    let mut out = channel_rows(&st, org, &ids, true).await?;
    for c in &mut out {
        let owner: Option<Uuid> = serde_json::from_value(c["agent"]["id"].clone()).ok();
        let created_by: Option<Uuid> = serde_json::from_value(c["created_by"].clone()).unwrap_or(None);
        c["can_manage"] = json!(match owner {
            Some(o) => managed.contains(&o),
            None => acc.all(Res::Agents) || created_by == Some(acc.user_id),
        });
        c["movable_to"] = match c["plugin"].as_object() {
            Some(p) => {
                let (name, channel) = (p["name"].as_str().unwrap_or(""), p["channel"].as_str().unwrap_or(""));
                json!(offers.iter().filter(|o| o.1 == name && o.2 == channel).map(|o| o.0).collect::<Vec<_>>())
            }
            None => json!(managed),
        };
    }
    Ok(Json(json!({ "channels": out, "refused": refused_rows(&st, org, &ids, true).await? })))
}

#[derive(Deserialize)]
pub struct AssignBody {
    /// The agent to attach it to; null detaches it.
    agent_id: Option<Uuid>,
}

/// Attach an account to an agent, move it to another, or detach it (`agent_id` null).
/// Its conversations start over; the earlier ones stay in the first agent's history.
/// A plugin's account moves to the same plugin installed on the other agent, and is
/// never left without an agent.
pub async fn assign(
    State(st): State<AppState>,
    actor: Actor,
    Path(cid): Path<Uuid>,
    Json(b): Json<AssignBody>,
) -> ApiResult<Json<Value>> {
    let (c, from, _) = managed(&st, &actor, cid, None).await?;
    if b.agent_id == c.agent_id {
        return Ok(Json(json!({ "ok": true })));
    }
    let plugin_name: Option<String> = match c.plugin_id {
        Some(pid) => {
            sqlx::query_scalar("SELECT name FROM agent_plugins WHERE id = $1").bind(pid).fetch_optional(&st.db).await?
        }
        None => None,
    };
    let to = match b.agent_id {
        Some(id) => {
            let (to, to_acc) = agents::load(&st, &actor, id).await?;
            if to.org_id != c.org_id {
                return Err(AppError::NotFound("agent".into()));
            }
            to_acc.require_manage(Res::Agents, to.team_id, to.created_by)?;
            Some(to)
        }
        None if c.kind == "plugin" => {
            return Err(bad("an account from a plugin stays with an agent that has the plugin; move it or delete it"))
        }
        None => None,
    };
    let plugin = match (&to, &plugin_name, &c.plugin_channel) {
        (Some(to), Some(pname), Some(channel)) => {
            let pid: Option<Uuid> = sqlx::query_scalar(&format!(
                "SELECT id FROM {} p WHERE name = $2 AND channels ? $3 LIMIT 1",
                crate::plugins::AGENT_PLUGINS
            ))
            .bind(to.id)
            .bind(pname)
            .bind(channel)
            .fetch_optional(&st.db)
            .await?;
            Some(pid.ok_or_else(|| {
                bad(format!(
                    "{} has no {pname} plugin with the {channel} account type; install it on that agent or for the whole organization first",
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
    .bind(to.as_ref().map(|a| a.id))
    .bind(plugin)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM channel_threads WHERE channel_id = $1").bind(cid).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(
        &st.db,
        Some(c.org_id),
        By::User(&actor),
        if to.is_some() { "agent.channel.assign" } else { "agent.channel.detach" },
        &format!("{} · {} → {}", c.name, agent_label(&from), agent_label(&to)),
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
    /// Answer everyone who writes, whoever is listed.
    everyone: Option<bool>,
    groups: Option<bool>,
    enabled: Option<bool>,
    /// For a plugin's account: the installed plugin, its account type, and the settings.
    plugin_id: Option<Uuid>,
    channel: Option<String>,
    vars: Option<HashMap<String, String>>,
    /// When adding from the organization's page: the agent to attach it to, if any.
    agent_id: Option<Uuid>,
}

/// The settings a plugin channel takes, from the plugin's declaration.
async fn plugin_channel(st: &AppState, agent: Uuid, pid: Uuid, channel: &str) -> ApiResult<(String, Value)> {
    let row: Option<(String, Value)> = sqlx::query_as(&format!(
        "SELECT name, channels -> $3 FROM {} p WHERE p.id = $2 AND channels ? $3",
        crate::plugins::AGENT_PLUGINS
    ))
    .bind(agent)
    .bind(pid)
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

/// Add an account to `org`, attached to `agent` or to none.
async fn add(
    st: &AppState,
    actor: &Actor,
    org: Uuid,
    agent: Option<AgentRow>,
    b: ChannelBody,
) -> ApiResult<Json<Value>> {
    let kind = b.kind.unwrap_or_default();
    if !channels::KINDS.contains(&kind.as_str()) {
        return Err(bad("kind must be telegram, slack or plugin"));
    }
    let cid = Uuid::new_v4();
    let (secrets, name, info, plugin) = if kind == "plugin" {
        let a = agent.as_ref().ok_or_else(|| bad("an account from a plugin needs the agent that has the plugin"))?;
        let (pid, channel) =
            b.plugin_id.zip(b.channel).ok_or_else(|| bad("a plugin's account needs plugin_id and channel"))?;
        let (_, config) = plugin_channel(st, a.id, pid, &channel).await?;
        let vars = merge_vars(HashMap::new(), b.vars.unwrap_or_default(), &config)?;
        let (name, info) = identify_plugin(st, a.id, cid, pid, &channel, &config, &vars).await?;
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
        "INSERT INTO agent_channels (id, org_id, agent_id, kind, name, secrets_enc, allowed, groups, info, status, created_by,
                                     plugin_id, plugin_channel, everyone)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
    )
    .bind(cid)
    .bind(org)
    .bind(agent.as_ref().map(|a| a.id))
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
    .bind(b.everyone.unwrap_or(false))
    .execute(&st.db)
    .await?;
    audit::record(
        &st.db,
        Some(org),
        By::User(actor),
        "agent.channel.add",
        &format!("{} · {kind} · {name}{}", agent_label(&agent), everyone_note(b.everyone.filter(|e| *e))),
    )
    .await;
    let base = st.cfg.public_url.trim_end_matches('/');
    Ok(Json(
        json!({ "id": cid, "name": name, "request_url": (kind == "slack").then(|| format!("{base}/api/channels/{cid}/slack")) }),
    ))
}

/// POST /api/agents/{id}/channels: an account attached to the agent.
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    add(&st, &actor, a.org_id, Some(a), b).await
}

/// POST /api/orgs/{org}/channels: an account attached to `agent_id`, or to no agent yet.
/// Anyone in the organization may add one; attaching it needs managing the agent.
pub async fn org_create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let agent = match b.agent_id {
        Some(id) => {
            let (a, acc) = agents::load(&st, &actor, id).await?;
            if a.org_id != org {
                return Err(AppError::NotFound("agent".into()));
            }
            acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
            Some(a)
        }
        None => {
            acc.require(Perm::AgentsCreate)?;
            None
        }
    };
    add(&st, &actor, org, agent, b).await
}

async fn change(st: &AppState, actor: &Actor, cid: Uuid, of: Option<Uuid>, b: ChannelBody) -> ApiResult<Json<Value>> {
    let (c, agent, _) = managed(st, actor, cid, of).await?;
    let mut name = c.name.clone();
    let mut secrets: Secrets =
        serde_json::from_slice(&st.crypto.open(&c.secrets_enc)?).map_err(|e| AppError::Internal(e.into()))?;
    let mut info = None;
    if let (Some(pid), Some(channel), Some(changes)) =
        (c.plugin_id, c.plugin_channel.clone(), b.vars.filter(|v| v.values().any(|x| !x.trim().is_empty())))
    {
        let aid = c.agent_id.ok_or_else(|| bad("the account has no agent"))?;
        let (_, config) = plugin_channel(st, aid, pid, &channel).await?;
        let vars = merge_vars(secrets.vars.clone(), changes, &config)?;
        let (n, i) = identify_plugin(st, aid, cid, pid, &channel, &config, &vars).await?;
        secrets.vars = vars;
        name = n;
        info = Some(i);
        // Another account or server: the old position in its stream means nothing.
        sqlx::query("UPDATE agent_channels SET poll_cursor = NULL WHERE id = $1").bind(cid).execute(&st.db).await?;
    } else if c.kind != "plugin"
        && (b.bot_token.as_deref().is_some_and(|t| !t.trim().is_empty())
            || b.signing_secret.as_deref().is_some_and(|t| !t.trim().is_empty()))
    {
        if let Some(t) = b.bot_token.filter(|t| !t.trim().is_empty()) {
            secrets.bot_token = t.trim().to_string();
        }
        if let Some(s) = b.signing_secret.filter(|t| !t.trim().is_empty()) {
            secrets.signing_secret = Some(s.trim().to_string());
        }
        let (n, i) = identify(&c.kind, &secrets).await?;
        name = n;
        info = Some(i);
    }
    sqlx::query(
        "UPDATE agent_channels SET name = $2, secrets_enc = $3, allowed = COALESCE($4, allowed), groups = COALESCE($5, groups),
                enabled = COALESCE($6, enabled), info = COALESCE($7, info), everyone = COALESCE($8, everyone),
                updated_at = now()
         WHERE id = $1",
    )
    .bind(cid)
    .bind(&name)
    .bind(st.crypto.seal(&serde_json::to_vec(&secrets).map_err(|e| AppError::Internal(e.into()))?))
    .bind(b.allowed.map(clean).transpose()?)
    .bind(b.groups)
    .bind(b.enabled)
    .bind(info)
    .bind(b.everyone)
    .execute(&st.db)
    .await?;
    audit::record(
        &st.db,
        Some(c.org_id),
        By::User(actor),
        "agent.channel.update",
        &format!("{} · {name}{}", agent_label(&agent), everyone_note(b.everyone)),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

/// What the audit log says about who may talk, when that changed.
fn everyone_note(everyone: Option<bool>) -> &'static str {
    match everyone {
        Some(true) => " · everyone may talk to it",
        Some(false) => " · only listed people",
        None => "",
    }
}

async fn remove(st: &AppState, actor: &Actor, cid: Uuid, of: Option<Uuid>) -> ApiResult<Json<Value>> {
    let (c, agent, _) = managed(st, actor, cid, of).await?;
    sqlx::query("DELETE FROM agent_channels WHERE id = $1").bind(cid).execute(&st.db).await?;
    audit::record(
        &st.db,
        Some(c.org_id),
        By::User(actor),
        "agent.channel.delete",
        &format!("{} · {}", agent_label(&agent), c.name),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PersonBody {
    user_key: String,
}

/// Let someone who was refused talk on the account.
async fn let_in(st: &AppState, actor: &Actor, cid: Uuid, of: Option<Uuid>, b: PersonBody) -> ApiResult<Json<Value>> {
    let (c, agent, _) = managed(st, actor, cid, of).await?;
    let key = b.user_key.trim().to_string();
    if key.is_empty() {
        return Err(bad("who?"));
    }
    let mut allowed = c.allowed;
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
        Some(c.org_id),
        By::User(actor),
        "agent.channel.allow",
        &format!("{} · {} · {key}", agent_label(&agent), c.name),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

async fn forget(st: &AppState, actor: &Actor, cid: Uuid, of: Option<Uuid>, b: PersonBody) -> ApiResult<Json<Value>> {
    let (c, _, _) = managed(st, actor, cid, of).await?;
    sqlx::query("DELETE FROM channel_refused WHERE channel_id = $1 AND user_key = $2")
        .bind(c.id)
        .bind(&b.user_key)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// The routes under an agent (`/api/agents/{id}/channels/{cid}…`), and the same under the
// account itself (`/api/channels/{cid}…`), which also reach accounts with no agent.

type AgentAccount = Path<(Uuid, Uuid)>;

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): AgentAccount,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    change(&st, &actor, cid, Some(id), b).await
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path((id, cid)): AgentAccount) -> ApiResult<Json<Value>> {
    remove(&st, &actor, cid, Some(id)).await
}

pub async fn allow(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): AgentAccount,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    let_in(&st, &actor, cid, Some(id), b).await
}

pub async fn dismiss(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, cid)): AgentAccount,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    forget(&st, &actor, cid, Some(id), b).await
}

pub async fn account_update(
    State(st): State<AppState>,
    actor: Actor,
    Path(cid): Path<Uuid>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    change(&st, &actor, cid, None, b).await
}

pub async fn account_delete(State(st): State<AppState>, actor: Actor, Path(cid): Path<Uuid>) -> ApiResult<Json<Value>> {
    remove(&st, &actor, cid, None).await
}

pub async fn account_allow(
    State(st): State<AppState>,
    actor: Actor,
    Path(cid): Path<Uuid>,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    let_in(&st, &actor, cid, None, b).await
}

pub async fn account_dismiss(
    State(st): State<AppState>,
    actor: Actor,
    Path(cid): Path<Uuid>,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    forget(&st, &actor, cid, None, b).await
}
