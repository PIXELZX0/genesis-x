//! An agent's channels (Telegram, Slack): see `crate::channels`.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    channels::{self, slack, telegram, Secrets},
    error::{bad, ApiResult, AppError},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

fn clean(list: Vec<String>) -> ApiResult<Vec<String>> {
    let out: Vec<String> = list.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if out.len() > 200 || out.iter().any(|s| s.len() > 100) {
        return Err(bad("list up to 200 people"));
    }
    Ok(out)
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    agents::load(&st, &actor, id).await?;
    type Row = (
        Uuid,
        String,
        String,
        Vec<String>,
        bool,
        bool,
        Option<String>,
        Option<String>,
        Option<chrono::DateTime<chrono::Utc>>,
        i64,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT c.id, c.kind, c.name, c.allowed, c.groups, c.enabled, c.status, c.last_error, c.last_event_at,
                (SELECT COUNT(*) FROM channel_threads t WHERE t.channel_id = c.id)
         FROM agent_channels c WHERE c.agent_id = $1 ORDER BY c.created_at",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let refused: Vec<(Uuid, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT r.channel_id, r.user_key, r.display, r.at FROM channel_refused r JOIN agent_channels c ON c.id = r.channel_id
         WHERE c.agent_id = $1 ORDER BY r.at DESC LIMIT 50",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let base = st.cfg.public_url.trim_end_matches('/').to_string();
    Ok(Json(json!({
        "channels": rows.into_iter().map(|(cid, kind, name, allowed, groups, enabled, status, error, at, threads)| json!({
            "id": cid, "kind": kind, "name": name, "allowed": allowed, "groups": groups, "enabled": enabled,
            "status": status, "last_error": error, "last_event_at": at, "conversations": threads,
            "request_url": (kind == "slack").then(|| format!("{base}/api/channels/{cid}/slack")),
        })).collect::<Vec<_>>(),
        "refused": refused.into_iter().map(|(cid, key, display, at)| json!({ "channel_id": cid, "user_key": key, "display": display, "at": at })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct ChannelBody {
    kind: Option<String>,
    bot_token: Option<String>,
    signing_secret: Option<String>,
    allowed: Option<Vec<String>>,
    groups: Option<bool>,
    enabled: Option<bool>,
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
        return Err(bad("kind must be telegram or slack"));
    }
    let secrets = Secrets {
        bot_token: b.bot_token.unwrap_or_default().trim().to_string(),
        signing_secret: b.signing_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
    };
    if secrets.bot_token.is_empty() {
        return Err(bad("the bot token is required"));
    }
    let (name, info) = identify(&kind, &secrets).await?;
    let cid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO agent_channels (id, agent_id, kind, name, secrets_enc, allowed, groups, info, status, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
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

async fn owned(st: &AppState, agent: Uuid, cid: Uuid) -> ApiResult<(String, String, Vec<u8>, Vec<String>)> {
    sqlx::query_as("SELECT kind, name, secrets_enc, allowed FROM agent_channels WHERE id = $1 AND agent_id = $2")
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
    let (kind, mut name, enc, _) = owned(&st, id, cid).await?;
    let mut secrets: Secrets =
        serde_json::from_slice(&st.crypto.open(&enc)?).map_err(|e| AppError::Internal(e.into()))?;
    let mut info = None;
    if b.bot_token.as_deref().is_some_and(|t| !t.trim().is_empty())
        || b.signing_secret.as_deref().is_some_and(|t| !t.trim().is_empty())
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
    let (_, name, _, _) = owned(&st, id, cid).await?;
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
    let (_, name, _, mut allowed) = owned(&st, id, cid).await?;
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
