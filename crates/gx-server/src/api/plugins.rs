//! Plugin repositories of an organization, and plugins installed on agents.
//!
//! Every organization has the official repository (`GX_PLUGIN_REPO`), which cannot be
//! removed; admins add community repositories. Anyone who can manage an agent installs
//! plugins on it from those repositories, and admins install them for the whole
//! organization, so that every agent has them (plugins with accounts, such as Matrix,
//! then need no agent picked). An installed plugin is a snapshot: it changes only when
//! someone updates it.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    looks::{self, Panel},
    plugin_api::{self, Decl, Endpoint},
    plugins::{self, Plugin, Source, Var},
    rbac::org_access,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

/// Catalogs older than this are refreshed in the background when listed.
const STALE_HOURS: i64 = 6;

type RepoRow = (
    Uuid,
    String,
    bool,
    String,
    String,
    Value,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<String>,
    chrono::DateTime<chrono::Utc>,
);
const REPO_COLS: &str = "id, source, is_default, name, description, catalog, synced_at, error, created_at";

fn repo_json(r: RepoRow, installed: &Installed) -> Value {
    let (id, source, is_default, name, description, mut catalog, synced_at, error, created_at) = r;
    if let Some(list) = catalog.as_array_mut() {
        for p in list {
            let key = (id, p["name"].as_str().unwrap_or("").to_string());
            p["installed_on"] = json!(installed.agents.get(&key).cloned().unwrap_or_default());
            p["installed_for_org"] = json!(installed.org.contains(&key));
        }
    }
    json!({
        "id": id, "source": source, "is_default": is_default, "name": name, "description": description,
        "plugins": catalog, "synced_at": synced_at, "error": error, "created_at": created_at,
        "url": format!("https://github.com/{}", source.split('@').next().unwrap_or(&source)),
    })
}

/// Make sure the organization has the official repository, and that only it is marked
/// as the default.
async fn ensure_default(st: &AppState, org: Uuid) -> ApiResult<()> {
    let Some(src) = st.cfg.plugin_repo.as_deref() else {
        sqlx::query("UPDATE plugin_repos SET is_default = false WHERE org_id = $1 AND is_default")
            .bind(org)
            .execute(&st.db)
            .await?;
        return Ok(());
    };
    sqlx::query("UPDATE plugin_repos SET is_default = (lower(source) = lower($2)) WHERE org_id = $1 AND is_default <> (lower(source) = lower($2))")
        .bind(org)
        .bind(src)
        .execute(&st.db)
        .await?;
    sqlx::query(
        "INSERT INTO plugin_repos (id, org_id, source, is_default) VALUES ($1, $2, $3, true)
         ON CONFLICT (org_id, lower(source)) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(org)
    .bind(src)
    .execute(&st.db)
    .await?;
    Ok(())
}

/// Repositories being synced right now, so overlapping requests do not download twice.
fn syncing() -> &'static Mutex<HashSet<Uuid>> {
    static S: std::sync::OnceLock<Mutex<HashSet<Uuid>>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default)
}

/// Download a repository and store its catalog. On failure the previous catalog stays and
/// the error is recorded.
pub async fn sync(st: &AppState, id: Uuid) -> Result<(), String> {
    if !syncing().lock().expect("lock").insert(id) {
        return Ok(());
    }
    let res = sync_inner(st, id).await;
    syncing().lock().expect("lock").remove(&id);
    if let Err(e) = &res {
        let _ = sqlx::query("UPDATE plugin_repos SET error = $2, synced_at = now() WHERE id = $1")
            .bind(id)
            .bind(e)
            .execute(&st.db)
            .await;
    }
    res
}

async fn sync_inner(st: &AppState, id: Uuid) -> Result<(), String> {
    let (source,): (String,) = sqlx::query_as("SELECT source FROM plugin_repos WHERE id = $1")
        .bind(id)
        .fetch_one(&st.db)
        .await
        .map_err(|e| e.to_string())?;
    let src = plugins::parse_source(&source)?;
    let tree = plugins::download(&src, true).await?;
    store_catalog(st, id, src, tree).await
}

/// Store the catalog of a downloaded repository.
async fn store_catalog(st: &AppState, id: Uuid, src: Source, tree: Arc<plugins::Tree>) -> Result<(), String> {
    let (name, description, catalog) = tokio::task::spawn_blocking(move || {
        let m = plugins::marketplace(&tree, &src)?;
        let catalog = plugins::catalog(&tree, &m);
        Ok::<_, String>((m.name, m.description, catalog))
    })
    .await
    .map_err(|e| e.to_string())??;
    sqlx::query(
        "UPDATE plugin_repos SET name = $2, description = $3, catalog = $4, synced_at = now(), error = NULL WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(description)
    .bind(json!(catalog))
    .execute(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Where a repository's plugins are installed, by (repository, plugin name).
#[derive(Default)]
struct Installed {
    /// The agents the user can see that have their own install.
    agents: HashMap<(Uuid, String), Vec<Value>>,
    /// Installed for the whole organization.
    org: HashSet<(Uuid, String)>,
}

/// Installed plugins by (repository, plugin name): the agents the user can see, and
/// those installed for the whole organization.
async fn installed_by_repo(st: &AppState, org: Uuid, acc: &crate::rbac::Access) -> ApiResult<Installed> {
    let rows: Vec<(Uuid, String, Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT p.repo_id, p.name, a.id, a.name, a.team_id FROM agent_plugins p JOIN agents a ON a.id = p.agent_id
         WHERE a.org_id = $1 AND p.repo_id IS NOT NULL ORDER BY a.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let mut out = Installed::default();
    for (repo, name, agent, agent_name, team) in rows {
        if acc.can_view(team) {
            out.agents.entry((repo, name)).or_default().push(json!({ "id": agent, "name": agent_name }));
        }
    }
    let org_rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT repo_id, name FROM agent_plugins WHERE org_id = $1 AND agent_id IS NULL AND repo_id IS NOT NULL",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    out.org = org_rows.into_iter().collect();
    Ok(out)
}

async fn load_repo(st: &AppState, id: Uuid) -> ApiResult<(RepoRow, Uuid)> {
    let row: Option<(Uuid,)> =
        sqlx::query_as("SELECT org_id FROM plugin_repos WHERE id = $1").bind(id).fetch_optional(&st.db).await?;
    let (org,) = row.ok_or_else(|| AppError::NotFound("plugin repository".into()))?;
    let r: RepoRow = sqlx::query_as(&format!("SELECT {REPO_COLS} FROM plugin_repos WHERE id = $1"))
        .bind(id)
        .fetch_one(&st.db)
        .await?;
    Ok((r, org))
}

/// `GET /api/orgs/{org}/plugin-repos`: repositories with their catalogs. Repositories
/// never synced are synced now; stale ones are refreshed in the background.
pub async fn list_repos(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    ensure_default(&st, org).await?;
    let never: Vec<(Uuid,)> = sqlx::query_as("SELECT id FROM plugin_repos WHERE org_id = $1 AND synced_at IS NULL")
        .bind(org)
        .fetch_all(&st.db)
        .await?;
    futures::future::join_all(never.iter().map(|(id,)| sync(&st, *id))).await;
    let stale: Vec<(Uuid,)> = sqlx::query_as(&format!(
        "SELECT id FROM plugin_repos WHERE org_id = $1 AND synced_at < now() - interval '{STALE_HOURS} hours'"
    ))
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    for (id,) in stale {
        let st = st.clone();
        tokio::spawn(async move {
            let _ = sync(&st, id).await;
        });
    }
    let rows: Vec<RepoRow> = sqlx::query_as(&format!(
        "SELECT {REPO_COLS} FROM plugin_repos WHERE org_id = $1 ORDER BY is_default DESC, created_at"
    ))
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let installed = installed_by_repo(&st, org, &acc).await?;
    Ok(Json(json!(rows.into_iter().map(|r| repo_json(r, &installed)).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct AddRepo {
    source: String,
}

/// `POST /api/orgs/{org}/plugin-repos`: add a community repository (admins).
pub async fn add_repo(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<AddRepo>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    acc.require_admin()?;
    let src = plugins::parse_source(&b.source).map_err(bad)?;
    let source = src.to_string();
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO plugin_repos (id, org_id, source, created_by) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(org)
        .bind(&source)
        .bind(actor.user_id)
        .execute(&st.db)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict(format!("{source} is already added")),
            other => other,
        })?;
    if let Err(e) = sync(&st, id).await {
        sqlx::query("DELETE FROM plugin_repos WHERE id = $1").bind(id).execute(&st.db).await?;
        return Err(bad(e));
    }
    audit::record(&st.db, Some(org), By::User(&actor), "plugin.repo.add", &source).await;
    let (r, _) = load_repo(&st, id).await?;
    Ok(Json(repo_json(r, &installed_by_repo(&st, org, &acc).await?)))
}

/// `POST /api/plugin-repos/{id}/sync`: download the repository's catalog again (admins).
pub async fn sync_repo(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (_, org) = load_repo(&st, id).await?;
    let acc = org_access(&st.db, &actor, org).await?;
    acc.require_admin()?;
    sync(&st, id).await.map_err(bad)?;
    let (r, _) = load_repo(&st, id).await?;
    Ok(Json(repo_json(r, &installed_by_repo(&st, org, &acc).await?)))
}

/// `DELETE /api/plugin-repos/{id}`: remove a community repository (admins). Plugins
/// installed from it stay installed but can no longer be updated.
pub async fn delete_repo(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, org) = load_repo(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    if r.2 {
        return Err(bad("the official plugin repository cannot be removed"));
    }
    sqlx::query("DELETE FROM plugin_repos WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "plugin.repo.remove", &r.1).await;
    Ok(Json(json!({ "ok": true })))
}

// ---- Installed plugins: on one agent, or for the whole organization ----

#[derive(sqlx::FromRow)]
struct InstalledRow {
    id: Uuid,
    repo_id: Option<Uuid>,
    source: String,
    name: String,
    version: Option<String>,
    description: String,
    digest: String,
    skills: Value,
    mcp_servers: Value,
    vars: Value,
    env_enc: Option<Vec<u8>>,
    enabled: bool,
    installed_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
    channels: Value,
    hooks: Value,
    providers: Value,
    agent_id: Option<Uuid>,
    org_id: Uuid,
    api: Option<Value>,
    api_vm: Option<Uuid>,
    api_open: Vec<String>,
    panel: Option<Value>,
}

const INSTALLED_COLS: &str =
    "id, repo_id, source, name, version, description, digest, skills, mcp_servers, vars, env_enc,
     enabled, installed_at, updated_at, channels, hooks, providers, agent_id, org_id, api, api_vm, api_open, panel";

/// Latest digests and versions in the organization's catalogs, by (repository, plugin).
async fn latest(st: &AppState, org: Uuid) -> ApiResult<HashMap<(Uuid, String), (Option<String>, Option<String>)>> {
    let repos: Vec<(Uuid, Value)> =
        sqlx::query_as("SELECT id, catalog FROM plugin_repos WHERE org_id = $1").bind(org).fetch_all(&st.db).await?;
    Ok(repos
        .into_iter()
        .flat_map(|(id, cat)| {
            cat.as_array().cloned().unwrap_or_default().into_iter().map(move |p| {
                (
                    (id, p["name"].as_str().unwrap_or("").to_string()),
                    (p["digest"].as_str().map(String::from), p["version"].as_str().map(String::from)),
                )
            })
        })
        .collect())
}

/// Whether version `a` comes before `b`. Versions that are not dotted numbers have no order.
fn older(a: &str, b: &str) -> bool {
    fn parts(v: &str) -> Option<Vec<u64>> {
        let mut p: Vec<u64> = v.trim_start_matches('v').split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        while p.last() == Some(&0) {
            p.pop();
        }
        Some(p)
    }
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a < b)
}

/// An installed plugin as the panel shows it. `scope` is `org` for one installed for the
/// whole organization, `agent` for an agent's own.
fn installed_json(
    st: &AppState,
    r: InstalledRow,
    latest: &HashMap<(Uuid, String), (Option<String>, Option<String>)>,
) -> Value {
    let set: HashSet<String> = decrypt_env(st, r.env_enc.as_deref()).into_keys().collect();
    let vars: Vec<Value> = serde_json::from_value::<Vec<Var>>(r.vars)
        .unwrap_or_default()
        .into_iter()
        .map(|v| json!({ "name": v.name, "required": v.required, "set": set.contains(&v.name) }))
        .collect();
    let new = r.repo_id.and_then(|repo| latest.get(&(repo, r.name.clone())));
    // Plugins fetched from other repositories have no digest in the catalog; their
    // marketplace version is compared instead.
    let update = new.and_then(|(d, v)| {
        let newer = match (d, v, &r.version) {
            (Some(d), Some(v), Some(iv)) => *d != r.digest && !older(v, iv),
            (Some(d), _, _) => *d != r.digest,
            (None, Some(v), Some(iv)) => v != iv && !older(v, iv),
            _ => false,
        };
        // Changed files under the same version: an update, but the number says nothing.
        newer.then(|| json!({ "version": v.as_ref().filter(|v| r.version.as_ref() != Some(*v)) }))
    });
    // Only the organization's copy serves the plugin's API.
    let api = r.api.and_then(|a| serde_json::from_value::<Decl>(a).ok()).map(|d| match r.agent_id {
        None => plugin_api::installed_summary(st, r.org_id, &r.name, &d, r.api_vm, &r.api_open),
        Some(_) => plugin_api::summary(&d),
    });
    json!({
        "id": r.id, "repo_id": r.repo_id, "source": r.source, "name": r.name, "version": r.version,
        "description": r.description, "digest": r.digest, "enabled": r.enabled, "installed_at": r.installed_at,
        "updated_at": r.updated_at,
        "scope": if r.agent_id.is_some() { "agent" } else { "org" },
        "skills": r.skills.as_array().cloned().unwrap_or_default().iter()
            .map(|s| json!({ "name": s["name"], "description": s["description"] })).collect::<Vec<_>>(),
        "mcp": plugins::mcp_summary(r.mcp_servers.as_object().unwrap_or(&Map::new())),
        "channels": plugins::channel_summary(r.channels.as_object().unwrap_or(&Map::new())),
        "hooks": plugins::hook_summary(&serde_json::from_value::<Vec<plugins::HookDef>>(r.hooks).unwrap_or_default()),
        "providers": plugins::provider_summary(r.providers.as_object().unwrap_or(&Map::new())),
        "api": api,
        "panel": r.panel.and_then(|p| serde_json::from_value::<Panel>(p).ok()).map(|p| looks::summary(&p)),
        "vars": vars,
        "update": update,
        "repo_removed": r.repo_id.is_none(),
    })
}

/// `GET /api/agents/{id}/plugins`: the agent's own plugins, and those installed for its
/// organization that it has no own copy of (`scope` org; changed on the Plugins page).
pub async fn list(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, _) = agents::load(&st, &actor, id).await?;
    let rows: Vec<InstalledRow> =
        sqlx::query_as(&format!("SELECT {INSTALLED_COLS} FROM {} p ORDER BY name", plugins::AGENT_PLUGINS))
            .bind(a.id)
            .fetch_all(&st.db)
            .await?;
    let latest = latest(&st, a.org_id).await?;
    Ok(Json(json!(rows.into_iter().map(|r| installed_json(&st, r, &latest)).collect::<Vec<_>>())))
}

/// `GET /api/orgs/{org}/plugins`: plugins installed for the whole organization.
pub async fn org_list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<InstalledRow> = sqlx::query_as(&format!(
        "SELECT {INSTALLED_COLS} FROM agent_plugins WHERE org_id = $1 AND agent_id IS NULL ORDER BY name"
    ))
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let latest = latest(&st, org).await?;
    Ok(Json(json!(rows.into_iter().map(|r| installed_json(&st, r, &latest)).collect::<Vec<_>>())))
}

fn decrypt_env(st: &AppState, enc: Option<&[u8]>) -> HashMap<String, String> {
    enc.and_then(|e| st.crypto.open(e).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn seal_env(st: &AppState, env: &HashMap<String, String>) -> Option<Vec<u8>> {
    (!env.is_empty()).then(|| st.crypto.seal(&serde_json::to_vec(env).unwrap_or_default()))
}

/// Merge submitted values: a string sets a value, null or "" removes it. Only the
/// plugin's own placeholders are kept.
fn merge_env(
    mut env: HashMap<String, String>,
    changes: &HashMap<String, Option<String>>,
    vars: &[Var],
) -> HashMap<String, String> {
    for (k, v) in changes {
        match v.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() => {
                env.insert(k.clone(), v.to_string());
            }
            _ => {
                env.remove(k);
            }
        }
    }
    env.retain(|k, _| vars.iter().any(|v| &v.name == k));
    env
}

/// Fetch a plugin from one of the organization's repositories.
async fn fetch(st: &AppState, org: Uuid, repo: Uuid, name: &str) -> ApiResult<(Plugin, String)> {
    let row: Option<(String,)> = sqlx::query_as("SELECT source FROM plugin_repos WHERE id = $1 AND org_id = $2")
        .bind(repo)
        .bind(org)
        .fetch_optional(&st.db)
        .await?;
    let (source,) = row.ok_or_else(|| bad("unknown plugin repository"))?;
    let src: Source = plugins::parse_source(&source).map_err(bad)?;
    let tree = plugins::download(&src, false).await.map_err(AppError::Unavailable)?;
    let m = plugins::marketplace(&tree, &src).map_err(bad)?;
    let p = plugins::fetch_plugin(&tree, &m, name).await.map_err(bad)?;
    // The list was read earlier, perhaps before this version came out. Without this it
    // would go on showing the old one beside the plugin just installed.
    if let Err(e) = store_catalog(st, repo, src, tree).await {
        tracing::warn!("catalog of {source}: {e}");
    }
    Ok((p, source))
}

/// Plugins with MCP servers need the agent's `mcp` tool group. (One installed for the
/// organization brings the tool along at run time instead; see `PluginSet::has_mcp`.)
async fn enable_mcp(st: &AppState, agent: Uuid, p: &Plugin) -> ApiResult<()> {
    if !p.mcp.is_empty() {
        sqlx::query("UPDATE agents SET tools = array_append(tools, 'mcp') WHERE id = $1 AND NOT ('mcp' = ANY(tools))")
            .bind(agent)
            .execute(&st.db)
            .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Install {
    repo_id: Uuid,
    plugin: String,
    #[serde(default)]
    env: HashMap<String, Option<String>>,
}

/// Store a fetched plugin for `agent`, or for the whole organization when it is None.
async fn insert(
    st: &AppState,
    actor: &Actor,
    org: Uuid,
    agent: Option<Uuid>,
    repo: Uuid,
    source: &str,
    p: &Plugin,
    env: &HashMap<String, String>,
) -> ApiResult<Uuid> {
    let pid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO agent_plugins (id, agent_id, org_id, repo_id, source, name, version, description, digest, skills,
                                    mcp_servers, vars, bundle, env_enc, installed_by, channels, hooks, providers, api,
                                    panel)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)",
    )
    .bind(pid)
    .bind(agent)
    .bind(org)
    .bind(repo)
    .bind(source)
    .bind(&p.name)
    .bind(&p.version)
    .bind(&p.description)
    .bind(&p.digest)
    .bind(json!(p.skills))
    .bind(Value::Object(p.mcp.clone()))
    .bind(json!(p.vars))
    .bind(&p.bundle)
    .bind(seal_env(st, env))
    .bind(actor.user_id)
    .bind(Value::Object(p.channels.clone()))
    .bind(json!(p.hooks))
    .bind(Value::Object(p.providers.clone()))
    .bind(p.api.as_ref().map(|a| json!(a)))
    .bind(p.panel.as_ref().map(|x| json!(x)))
    .execute(&st.db)
    .await
    .map_err(|e| match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict(format!("{} is already installed", p.name)),
        other => other,
    })?;
    Ok(pid)
}

/// `POST /api/agents/{id}/plugins`: install a plugin from a repository on one agent.
pub async fn install(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<Install>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let (exists,): (bool,) =
        sqlx::query_as("SELECT EXISTS (SELECT 1 FROM agent_plugins WHERE agent_id = $1 AND name = $2)")
            .bind(a.id)
            .bind(&b.plugin)
            .fetch_one(&st.db)
            .await?;
    if exists {
        return Err(AppError::Conflict(format!("{} is already installed on {}", b.plugin, a.name)));
    }
    let (p, source) = fetch(&st, a.org_id, b.repo_id, &b.plugin).await?;
    let env = merge_env(HashMap::new(), &b.env, &p.vars);
    let pid = insert(&st, &actor, a.org_id, Some(a.id), b.repo_id, &source, &p, &env).await?;
    // The agent's own copy takes the organization's place: its accounts move over.
    sqlx::query(
        "UPDATE agent_channels c SET plugin_id = $1, updated_at = now()
         FROM agent_plugins o, agent_plugins mine
         WHERE c.agent_id = $2 AND o.id = c.plugin_id AND o.agent_id IS NULL AND o.name = $3
           AND mine.id = $1 AND mine.channels ? c.plugin_channel",
    )
    .bind(pid)
    .bind(a.id)
    .bind(&p.name)
    .execute(&st.db)
    .await?;
    enable_mcp(&st, a.id, &p).await?;
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(&actor),
        "agent.plugin.install",
        &format!("{} · {}", a.name, p.name),
    )
    .await;
    Ok(Json(json!({ "id": pid, "name": p.name, "version": p.version })))
}

/// `POST /api/orgs/{org}/plugins`: install a plugin for every agent of the organization,
/// those made later too (admins). An agent's own install of it keeps its place.
pub async fn org_install(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Install>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let (exists,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM agent_plugins WHERE org_id = $1 AND agent_id IS NULL AND name = $2)",
    )
    .bind(org)
    .bind(&b.plugin)
    .fetch_one(&st.db)
    .await?;
    if exists {
        return Err(AppError::Conflict(format!("{} is already installed for the organization", b.plugin)));
    }
    let (p, source) = fetch(&st, org, b.repo_id, &b.plugin).await?;
    let env = merge_env(HashMap::new(), &b.env, &p.vars);
    let pid = insert(&st, &actor, org, None, b.repo_id, &source, &p, &env).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "org.plugin.install", &p.name).await;
    Ok(Json(json!({ "id": pid, "name": p.name, "version": p.version })))
}

/// An installed plugin the person may change: (org, agent row if it is an agent's,
/// repository, name, vars, sealed values).
struct Owned {
    org: Uuid,
    agent: Option<crate::runtime::tools::AgentRow>,
    repo: Option<Uuid>,
    name: String,
    vars: Value,
    env: Option<Vec<u8>>,
}

impl Owned {
    /// For the audit log: "agent · plugin", or the plugin alone.
    fn label(&self) -> String {
        match &self.agent {
            Some(a) => format!("{} · {}", a.name, self.name),
            None => self.name.clone(),
        }
    }
    fn action(&self, what: &str) -> String {
        format!("{}.plugin.{what}", if self.agent.is_some() { "agent" } else { "org" })
    }
}

async fn load_installed(st: &AppState, actor: &Actor, id: Uuid, pid: Uuid) -> ApiResult<Owned> {
    let (a, acc) = agents::load(st, actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let row: Option<(Option<Uuid>, String, Value, Option<Vec<u8>>)> =
        sqlx::query_as("SELECT repo_id, name, vars, env_enc FROM agent_plugins WHERE id = $1 AND agent_id = $2")
            .bind(pid)
            .bind(a.id)
            .fetch_optional(&st.db)
            .await?;
    let (repo, name, vars, env) = row.ok_or_else(|| AppError::NotFound("plugin".into()))?;
    Ok(Owned { org: a.org_id, agent: Some(a), repo, name, vars, env })
}

/// A plugin installed for the whole organization; only admins change those.
async fn load_org_installed(st: &AppState, actor: &Actor, pid: Uuid) -> ApiResult<Owned> {
    let row: Option<(Uuid, Option<Uuid>, String, Value, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT org_id, repo_id, name, vars, env_enc FROM agent_plugins WHERE id = $1 AND agent_id IS NULL",
    )
    .bind(pid)
    .fetch_optional(&st.db)
    .await?;
    let (org, repo, name, vars, env) = row.ok_or_else(|| AppError::NotFound("plugin".into()))?;
    org_access(&st.db, actor, org).await?.require_admin()?;
    Ok(Owned { org, agent: None, repo, name, vars, env })
}

#[derive(Deserialize)]
pub struct Patch {
    enabled: Option<bool>,
    env: Option<HashMap<String, Option<String>>>,
    /// The computer the plugin's API runs on; null for none.
    #[serde(default, deserialize_with = "agents::double")]
    api_vm: Option<Option<Uuid>>,
    /// Open the API's public routes, as they are now, to callers who are not signed in.
    api_public: Option<bool>,
}

/// Set up the API of a plugin installed for the organization.
async fn patch_api(st: &AppState, pid: Uuid, o: &Owned, b: &Patch) -> ApiResult<()> {
    if b.api_vm.is_none() && b.api_public.is_none() {
        return Ok(());
    }
    let api: Option<Value> = sqlx::query_scalar("SELECT api FROM agent_plugins WHERE id = $1 AND agent_id IS NULL")
        .bind(pid)
        .fetch_optional(&st.db)
        .await?
        .flatten();
    let decl: Decl = api
        .and_then(|a| serde_json::from_value(a).ok())
        .ok_or_else(|| bad("only a plugin with an API, installed for the whole organization, has this setting"))?;
    if let Some(vm) = b.api_vm {
        if let Some(vm) = vm {
            let (ours,): (bool,) = sqlx::query_as("SELECT EXISTS (SELECT 1 FROM vms WHERE id = $1 AND org_id = $2)")
                .bind(vm)
                .bind(o.org)
                .fetch_one(&st.db)
                .await?;
            if !ours {
                return Err(bad("unknown computer"));
            }
        }
        sqlx::query("UPDATE agent_plugins SET api_vm = $2 WHERE id = $1").bind(pid).bind(vm).execute(&st.db).await?;
    }
    if let Some(public) = b.api_public {
        sqlx::query("UPDATE agent_plugins SET api_open = $2 WHERE id = $1")
            .bind(pid)
            .bind(if public { decl.public_routes() } else { Vec::new() })
            .execute(&st.db)
            .await?;
    }
    Ok(())
}

async fn apply_patch(st: &AppState, actor: &Actor, pid: Uuid, o: Owned, b: Patch) -> ApiResult<Json<Value>> {
    let before = Endpoint::load(st, pid).await?;
    patch_api(st, pid, &o, &b).await?;
    if let Some(enabled) = b.enabled {
        sqlx::query("UPDATE agent_plugins SET enabled = $2 WHERE id = $1")
            .bind(pid)
            .bind(enabled)
            .execute(&st.db)
            .await?;
    }
    if let Some(changes) = &b.env {
        let vars: Vec<Var> = serde_json::from_value(o.vars.clone()).unwrap_or_default();
        let env = merge_env(decrypt_env(st, o.env.as_deref()), changes, &vars);
        sqlx::query("UPDATE agent_plugins SET env_enc = $2 WHERE id = $1")
            .bind(pid)
            .bind(seal_env(st, &env))
            .execute(&st.db)
            .await?;
    }
    if let Some(e) = before {
        e.retire(st, Endpoint::load(st, pid).await?.as_ref());
    }
    let what = match b.api_public {
        Some(true) => format!("{} · public API routes opened", o.label()),
        Some(false) => format!("{} · public API routes closed", o.label()),
        None => o.label(),
    };
    audit::record(&st.db, Some(o.org), By::User(actor), &o.action("update"), &what).await;
    Ok(Json(json!({ "ok": true })))
}

/// `PATCH /api/agents/{id}/plugins/{pid}`: turn a plugin on or off, or set its values.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
    Json(b): Json<Patch>,
) -> ApiResult<Json<Value>> {
    let o = load_installed(&st, &actor, id, pid).await?;
    apply_patch(&st, &actor, pid, o, b).await
}

/// `PATCH /api/org-plugins/{pid}`: the same for a plugin installed for the organization.
pub async fn org_update(
    State(st): State<AppState>,
    actor: Actor,
    Path(pid): Path<Uuid>,
    Json(b): Json<Patch>,
) -> ApiResult<Json<Value>> {
    let o = load_org_installed(&st, &actor, pid).await?;
    apply_patch(&st, &actor, pid, o, b).await
}

async fn apply_upgrade(st: &AppState, actor: &Actor, pid: Uuid, o: Owned) -> ApiResult<Json<Value>> {
    let repo = o.repo.ok_or_else(|| bad("the repository this plugin came from was removed"))?;
    let (p, source) = fetch(st, o.org, repo, &o.name).await?;
    let env = merge_env(decrypt_env(st, o.env.as_deref()), &HashMap::new(), &p.vars);
    let before = Endpoint::load(st, pid).await?;
    // Routes that stay public stay open; the admin has not seen the new ones.
    let public = p.api.as_ref().map(Decl::public_routes).unwrap_or_default();
    sqlx::query(
        "UPDATE agent_plugins SET source = $2, version = $3, description = $4, digest = $5, skills = $6, mcp_servers = $7,
                                  vars = $8, bundle = $9, env_enc = $10, channels = $11, hooks = $12, providers = $13, api = $14,
                                  api_open = ARRAY(SELECT r FROM unnest(api_open) r WHERE r = ANY($15)), panel = $16, updated_at = now()
         WHERE id = $1",
    )
    .bind(pid)
    .bind(&source)
    .bind(&p.version)
    .bind(&p.description)
    .bind(&p.digest)
    .bind(json!(p.skills))
    .bind(Value::Object(p.mcp.clone()))
    .bind(json!(p.vars))
    .bind(&p.bundle)
    .bind(seal_env(st, &env))
    .bind(Value::Object(p.channels.clone()))
    .bind(json!(p.hooks))
    .bind(Value::Object(p.providers.clone()))
    .bind(p.api.as_ref().map(|a| json!(a)))
    .bind(&public)
    .bind(p.panel.as_ref().map(|x| json!(x)))
    .execute(&st.db)
    .await?;
    if let Some(e) = before {
        e.retire(st, Endpoint::load(st, pid).await?.as_ref());
    }
    if let Some(a) = &o.agent {
        enable_mcp(st, a.id, &p).await?;
    }
    audit::record(&st.db, Some(o.org), By::User(actor), &o.action("upgrade"), &o.label()).await;
    Ok(Json(json!({ "ok": true, "version": p.version, "digest": p.digest })))
}

/// `POST /api/agents/{id}/plugins/{pid}/update`: install the repository's current version.
pub async fn upgrade(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let o = load_installed(&st, &actor, id, pid).await?;
    apply_upgrade(&st, &actor, pid, o).await
}

/// `POST /api/org-plugins/{pid}/update`
pub async fn org_upgrade(State(st): State<AppState>, actor: Actor, Path(pid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let o = load_org_installed(&st, &actor, pid).await?;
    apply_upgrade(&st, &actor, pid, o).await
}

/// Removes an installed plugin. Accounts that ran through it move to the copy their agent
/// still has (its own, or the organization's) when that copy has the account type;
/// the rest go with the plugin. Model providers do not: a plugin that still has any stays.
async fn apply_remove(st: &AppState, actor: &Actor, pid: Uuid, o: Owned) -> ApiResult<Json<Value>> {
    let used: Vec<String> =
        sqlx::query_scalar("SELECT name FROM provider_credentials WHERE plugin_id = $1 ORDER BY created_at")
            .bind(pid)
            .fetch_all(&st.db)
            .await?;
    if !used.is_empty() {
        return Err(AppError::Conflict(format!(
            "{} is in use by the model providers {}; delete them on the Providers page first",
            o.name,
            used.join(", ")
        )));
    }
    let before = Endpoint::load(st, pid).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "UPDATE agent_channels c SET plugin_id = other.id, updated_at = now()
         FROM agents a, agent_plugins other
         WHERE c.plugin_id = $1 AND a.id = c.agent_id AND other.id <> $1 AND other.name = $2
           AND (other.agent_id = a.id OR (other.agent_id IS NULL AND other.org_id = a.org_id))
           AND other.channels ? c.plugin_channel",
    )
    .bind(pid)
    .bind(&o.name)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM agent_plugins WHERE id = $1").bind(pid).execute(&mut *tx).await?;
    tx.commit().await?;
    if let Some(e) = before {
        e.retire(st, None);
    }
    audit::record(&st.db, Some(o.org), By::User(actor), &o.action("remove"), &o.label()).await;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /api/agents/{id}/plugins/{pid}`
pub async fn remove(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let o = load_installed(&st, &actor, id, pid).await?;
    apply_remove(&st, &actor, pid, o).await
}

/// `DELETE /api/org-plugins/{pid}`
pub async fn org_remove(State(st): State<AppState>, actor: Actor, Path(pid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let o = load_org_installed(&st, &actor, pid).await?;
    apply_remove(&st, &actor, pid, o).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_versions_are_no_update() {
        assert!(older("1.0.0", "1.1.0") && older("1.9", "1.10.0") && older("v1.0.0", "1.0.1"));
        assert!(!older("1.1.0", "1.0.0") && !older("1.0", "1.0.0") && !older("1.0.0", "1.0.0"));
        // No order to go by: any change counts as an update.
        assert!(!older("1.0.0-beta", "1.0.0") && !older("main", "1.0.0"));
    }

    #[test]
    fn merges_values() {
        let vars = vec![Var { name: "A".into(), required: true }, Var { name: "B".into(), required: false }];
        let env = HashMap::from([("A".to_string(), "1".to_string()), ("OLD".to_string(), "x".to_string())]);
        let changes = HashMap::from([("B".to_string(), Some(" 2 ".to_string())), ("A".to_string(), None)]);
        let out = merge_env(env, &changes, &vars);
        assert_eq!(out, HashMap::from([("B".to_string(), "2".to_string())]));
    }
}
