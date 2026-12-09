//! Versions and updates (system administrators): the control plane's release, the
//! newest release on its channel (from GitHub), its nodes' releases, and update
//! requests. Updates run on the hosts: the panel only asks through the install
//! script's update folder (see `gx_proto::update`).
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{ApiResult, AppError},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use gx_proto::{node::ServerToNode, update};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

const REPO: &str = "PIXELZX0/genesis-x";
/// How long a GitHub answer is reused (errors: a shorter while).
const CHECK_TTL: Duration = Duration::from_secs(3600);
const ERROR_TTL: Duration = Duration::from_secs(300);
const LOG_LINES: usize = 60;

fn require_su(actor: &Actor) -> ApiResult<()> {
    if actor.is_superadmin && actor.key.is_none() {
        Ok(())
    } else {
        Err(AppError::Forbidden("only system administrators manage updates".into()))
    }
}

/// The release this server runs.
pub fn version(st: &AppState) -> String {
    st.cfg.release.clone().unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Release {
    version: String,
    url: String,
    published_at: Option<DateTime<Utc>>,
}

struct Checked {
    at: Instant,
    checked_at: DateTime<Utc>,
    result: Result<Option<Release>, String>,
}

fn cache() -> &'static Mutex<HashMap<String, Checked>> {
    static C: OnceLock<Mutex<HashMap<String, Checked>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The newest release on `channel`: `stable` skips prereleases, `beta` takes them too.
async fn fetch_newest(channel: &str) -> Result<Option<Release>, String> {
    #[derive(Deserialize)]
    struct Gh {
        tag_name: String,
        html_url: String,
        published_at: Option<DateTime<Utc>>,
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(concat!("genesis-x/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let url = if channel == "beta" {
        format!("https://api.github.com/repos/{REPO}/releases?per_page=1")
    } else {
        format!("https://api.github.com/repos/{REPO}/releases/latest")
    };
    let res = http.get(url).header("accept", "application/vnd.github+json").send().await.map_err(|e| e.to_string())?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(format!("GitHub answered {}", res.status()));
    }
    let gh: Option<Gh> = if channel == "beta" {
        res.json::<Vec<Gh>>().await.map_err(|e| e.to_string())?.into_iter().next()
    } else {
        Some(res.json::<Gh>().await.map_err(|e| e.to_string())?)
    };
    Ok(gh.map(|g| Release {
        version: g.tag_name.trim_start_matches('v').to_string(),
        url: g.html_url,
        published_at: g.published_at,
    }))
}

async fn newest(channel: &str, refresh: bool) -> (Result<Option<Release>, String>, DateTime<Utc>) {
    if !refresh {
        if let Some(c) = cache().lock().expect("update cache").get(channel) {
            let ttl = if c.result.is_ok() { CHECK_TTL } else { ERROR_TTL };
            if c.at.elapsed() < ttl {
                return (c.result.clone(), c.checked_at);
            }
        }
    }
    let result = fetch_newest(channel).await;
    let checked_at = Utc::now();
    cache()
        .lock()
        .expect("update cache")
        .insert(channel.to_string(), Checked { at: Instant::now(), checked_at, result: result.clone() });
    (result, checked_at)
}

#[derive(Deserialize)]
pub struct UpdatesQuery {
    #[serde(default)]
    refresh: bool,
}

/// `GET /api/system/updates`
pub async fn get(State(st): State<AppState>, actor: Actor, Query(q): Query<UpdatesQuery>) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let current = version(&st);
    let info = update::read(&st.cfg.update_dir);
    let channel = info.as_ref().map(|i| i.channel.clone()).unwrap_or_else(|| "stable".into());
    let (result, checked_at) = newest(&channel, q.refresh).await;
    let (latest, check_error) = match result {
        Ok(r) => (r, None),
        Err(e) => (None, Some(e)),
    };
    let newest_version = latest.as_ref().map(|r| r.version.clone());
    let behind = |v: &str| newest_version.as_deref().is_some_and(|n| update::newer(n, v));

    let rows: Vec<(Uuid, String, String, Option<String>, Option<Value>)> =
        sqlx::query_as("SELECT id, name, status, version, update_info FROM nodes ORDER BY name")
            .fetch_all(&st.db)
            .await?;
    let nodes: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, status, version, info)| {
            let online = st.hub.is_online(id);
            let info: Option<update::UpdateInfo> = info.and_then(|v| serde_json::from_value(v).ok());
            let newer = version.as_deref().is_some_and(&behind);
            json!({
                "id": id, "name": name, "status": status, "version": version,
                "update": info, "newer": newer,
                "can_update": online && newer && info.is_some(),
            })
        })
        .collect();

    Ok(Json(json!({
        "version": current,
        "channel": channel,
        "managed": info.is_some(),
        "update": info,
        "latest": latest,
        "newer": behind(&current),
        "checked_at": checked_at,
        "check_error": check_error,
        "log": if info.is_some() { update::log_tail(&st.cfg.update_dir, LOG_LINES) } else { Vec::new() },
        "nodes": nodes,
    })))
}

/// `POST /api/system/updates`: asks this server's host to install the newest release.
pub async fn request(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    if update::read(&st.cfg.update_dir).is_none() {
        return Err(AppError::Conflict(
            "this server was not installed with the install script; update it on its host".into(),
        ));
    }
    let dir = st.cfg.update_dir.clone();
    let by = actor.email.clone();
    tokio::task::spawn_blocking(move || update::request(&dir, &by))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|e| anyhow::anyhow!("cannot write the update request: {e}"))?;
    audit::record(&st.db, None, By::User(&actor), "system.update", &version(&st)).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/nodes/{id}/update`: asks a node's host to install the newest release.
pub async fn request_node(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let row: Option<(String, Option<Value>)> =
        sqlx::query_as("SELECT name, update_info FROM nodes WHERE id = $1").bind(id).fetch_optional(&st.db).await?;
    let (name, info) = row.ok_or_else(|| AppError::NotFound("node".into()))?;
    if info.is_none() {
        return Err(AppError::Conflict(format!(
            "{name} was not installed with the install script; update it on its host"
        )));
    }
    st.hub.send(id, ServerToNode::Update).map_err(|_| AppError::Conflict(format!("{name} is offline")))?;
    audit::record(&st.db, None, By::User(&actor), "node.update", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/nodes/update`: asks every node that can update to install the newest
/// release: those online, installed with the install script, behind the control
/// plane's channel and not already updating.
pub async fn request_all_nodes(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let channel = update::read(&st.cfg.update_dir).map(|i| i.channel).unwrap_or_else(|| "stable".into());
    let newest_version = match newest(&channel, false).await.0 {
        Ok(Some(r)) => r.version,
        Ok(None) => return Err(AppError::Conflict(format!("no release found on the {channel} channel"))),
        Err(e) => return Err(AppError::Unavailable(format!("could not check for new releases: {e}"))),
    };
    let rows: Vec<(Uuid, String, Option<String>, Option<Value>)> =
        sqlx::query_as("SELECT id, name, version, update_info FROM nodes ORDER BY name").fetch_all(&st.db).await?;
    let mut requested = Vec::new();
    for (id, name, version, info) in rows {
        let Some(info) = info.and_then(|v| serde_json::from_value::<update::UpdateInfo>(v).ok()) else { continue };
        let behind = version.as_deref().is_some_and(|v| update::newer(&newest_version, v));
        let busy = info.requested_at.is_some() || info.state.as_deref() == Some("running");
        if !behind || busy || !st.hub.is_online(id) {
            continue;
        }
        if st.hub.send(id, ServerToNode::Update).is_ok() {
            audit::record(&st.db, None, By::User(&actor), "node.update", &name).await;
            requested.push(name);
        }
    }
    Ok(Json(json!({ "requested": requested })))
}
