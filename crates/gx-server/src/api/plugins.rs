//! Plugin repositories of an organization, and plugins installed on agents.
//!
//! Every organization has the official repository (`GX_PLUGIN_REPO`), which cannot be
//! removed; admins add community repositories. Anyone who can manage an agent installs
//! plugins on it from those repositories. An installed plugin is a snapshot: it changes
//! only when someone updates it.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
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
    sync::Mutex,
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

fn repo_json(r: RepoRow, installed: &HashMap<(Uuid, String), Vec<Value>>) -> Value {
    let (id, source, is_default, name, description, mut catalog, synced_at, error, created_at) = r;
    if let Some(list) = catalog.as_array_mut() {
        for p in list {
            let key = (id, p["name"].as_str().unwrap_or("").to_string());
            p["installed_on"] = json!(installed.get(&key).cloned().unwrap_or_default());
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

/// Installed plugins by (repository, plugin name): the agents the user can see.
async fn installed_by_repo(
    st: &AppState,
    org: Uuid,
    acc: &crate::rbac::Access,
) -> ApiResult<HashMap<(Uuid, String), Vec<Value>>> {
    let rows: Vec<(Uuid, String, Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT p.repo_id, p.name, a.id, a.name, a.team_id FROM agent_plugins p JOIN agents a ON a.id = p.agent_id
         WHERE a.org_id = $1 AND p.repo_id IS NOT NULL ORDER BY a.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let mut out: HashMap<(Uuid, String), Vec<Value>> = HashMap::new();
    for (repo, name, agent, agent_name, team) in rows {
        if acc.can_view(team) {
            out.entry((repo, name)).or_default().push(json!({ "id": agent, "name": agent_name }));
        }
    }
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

// ---- Plugins installed on an agent ----

type InstalledRow = (
    Uuid,
    Option<Uuid>,
    String,
    String,
    Option<String>,
    String,
    String,
    Value,
    Value,
    Value,
    Option<Vec<u8>>,
    bool,
    chrono::DateTime<chrono::Utc>,
    chrono::DateTime<chrono::Utc>,
    Value,
    Value,
);

/// `GET /api/agents/{id}/plugins`
pub async fn list(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, _) = agents::load(&st, &actor, id).await?;
    let rows: Vec<InstalledRow> = sqlx::query_as(
        "SELECT id, repo_id, source, name, version, description, digest, skills, mcp_servers, vars, env_enc,
                enabled, installed_at, updated_at, channels, hooks
         FROM agent_plugins WHERE agent_id = $1 ORDER BY name",
    )
    .bind(a.id)
    .fetch_all(&st.db)
    .await?;
    // Latest digests from the repositories' catalogs, to show available updates.
    let repos: Vec<(Uuid, Value)> = sqlx::query_as("SELECT id, catalog FROM plugin_repos WHERE org_id = $1")
        .bind(a.org_id)
        .fetch_all(&st.db)
        .await?;
    let latest: HashMap<(Uuid, String), (Option<String>, Option<String>)> = repos
        .into_iter()
        .flat_map(|(id, cat)| {
            cat.as_array().cloned().unwrap_or_default().into_iter().map(move |p| {
                (
                    (id, p["name"].as_str().unwrap_or("").to_string()),
                    (p["digest"].as_str().map(String::from), p["version"].as_str().map(String::from)),
                )
            })
        })
        .collect();
    let mut out = Vec::new();
    for (
        pid,
        repo,
        source,
        name,
        version,
        description,
        digest,
        skills,
        mcp,
        vars,
        env,
        enabled,
        at,
        updated,
        channels,
        hooks,
    ) in rows
    {
        let set: HashSet<String> = decrypt_env(&st, env.as_deref()).into_keys().collect();
        let vars: Vec<Value> = serde_json::from_value::<Vec<Var>>(vars)
            .unwrap_or_default()
            .into_iter()
            .map(|v| json!({ "name": v.name, "required": v.required, "set": set.contains(&v.name) }))
            .collect();
        let new = repo.and_then(|r| latest.get(&(r, name.clone())));
        // Plugins fetched from other repositories have no digest in the catalog; their
        // marketplace version is compared instead.
        let update = new.and_then(|(d, v)| {
            let newer = match (d, v, &version) {
                (Some(d), _, _) => *d != digest,
                (None, Some(v), Some(iv)) => v != iv,
                _ => false,
            };
            newer.then(|| json!({ "version": v }))
        });
        out.push(json!({
            "id": pid, "repo_id": repo, "source": source, "name": name, "version": version, "description": description,
            "digest": digest, "enabled": enabled, "installed_at": at, "updated_at": updated,
            "skills": skills.as_array().cloned().unwrap_or_default().iter()
                .map(|s| json!({ "name": s["name"], "description": s["description"] })).collect::<Vec<_>>(),
            "mcp": plugins::mcp_summary(mcp.as_object().unwrap_or(&Map::new())),
            "channels": plugins::channel_summary(channels.as_object().unwrap_or(&Map::new())),
            "hooks": plugins::hook_summary(&serde_json::from_value::<Vec<plugins::HookDef>>(hooks).unwrap_or_default()),
            "vars": vars,
            "update": update,
            "repo_removed": repo.is_none(),
        }));
    }
    Ok(Json(json!(out)))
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
    Ok((p, source))
}

/// Plugins with MCP servers need the agent's `mcp` tool group.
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

/// `POST /api/agents/{id}/plugins`: install a plugin from a repository.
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
    let pid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO agent_plugins (id, agent_id, repo_id, source, name, version, description, digest, skills, mcp_servers,
                                    vars, bundle, env_enc, installed_by, channels, hooks)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
    )
    .bind(pid)
    .bind(a.id)
    .bind(b.repo_id)
    .bind(&source)
    .bind(&p.name)
    .bind(&p.version)
    .bind(&p.description)
    .bind(&p.digest)
    .bind(json!(p.skills))
    .bind(Value::Object(p.mcp.clone()))
    .bind(json!(p.vars))
    .bind(&p.bundle)
    .bind(seal_env(&st, &env))
    .bind(actor.user_id)
    .bind(Value::Object(p.channels.clone()))
    .bind(json!(p.hooks))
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

async fn load_installed(
    st: &AppState,
    actor: &Actor,
    id: Uuid,
    pid: Uuid,
) -> ApiResult<(crate::runtime::tools::AgentRow, Option<Uuid>, String, Value, Option<Vec<u8>>)> {
    let (a, acc) = agents::load(st, actor, id).await?;
    acc.require_manage(a.team_id, a.created_by)?;
    let row: Option<(Option<Uuid>, String, Value, Option<Vec<u8>>)> =
        sqlx::query_as("SELECT repo_id, name, vars, env_enc FROM agent_plugins WHERE id = $1 AND agent_id = $2")
            .bind(pid)
            .bind(a.id)
            .fetch_optional(&st.db)
            .await?;
    let (repo, name, vars, env) = row.ok_or_else(|| AppError::NotFound("plugin".into()))?;
    Ok((a, repo, name, vars, env))
}

#[derive(Deserialize)]
pub struct Patch {
    enabled: Option<bool>,
    env: Option<HashMap<String, Option<String>>>,
}

/// `PATCH /api/agents/{id}/plugins/{pid}`: turn a plugin on or off, or set its values.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
    Json(b): Json<Patch>,
) -> ApiResult<Json<Value>> {
    let (a, _, name, vars, env) = load_installed(&st, &actor, id, pid).await?;
    if let Some(enabled) = b.enabled {
        sqlx::query("UPDATE agent_plugins SET enabled = $2 WHERE id = $1")
            .bind(pid)
            .bind(enabled)
            .execute(&st.db)
            .await?;
    }
    if let Some(changes) = &b.env {
        let vars: Vec<Var> = serde_json::from_value(vars).unwrap_or_default();
        let env = merge_env(decrypt_env(&st, env.as_deref()), changes, &vars);
        sqlx::query("UPDATE agent_plugins SET env_enc = $2 WHERE id = $1")
            .bind(pid)
            .bind(seal_env(&st, &env))
            .execute(&st.db)
            .await?;
    }
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.plugin.update", &format!("{} · {name}", a.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/agents/{id}/plugins/{pid}/update`: install the repository's current version.
pub async fn upgrade(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, repo, name, _, env) = load_installed(&st, &actor, id, pid).await?;
    let repo = repo.ok_or_else(|| bad("the repository this plugin came from was removed"))?;
    let (p, source) = fetch(&st, a.org_id, repo, &name).await?;
    let env = merge_env(decrypt_env(&st, env.as_deref()), &HashMap::new(), &p.vars);
    sqlx::query(
        "UPDATE agent_plugins SET source = $2, version = $3, description = $4, digest = $5, skills = $6, mcp_servers = $7,
                                  vars = $8, bundle = $9, env_enc = $10, channels = $11, hooks = $12, updated_at = now()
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
    .bind(seal_env(&st, &env))
    .bind(Value::Object(p.channels.clone()))
    .bind(json!(p.hooks))
    .execute(&st.db)
    .await?;
    enable_mcp(&st, a.id, &p).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.plugin.upgrade", &format!("{} · {name}", a.name))
        .await;
    Ok(Json(json!({ "ok": true, "version": p.version, "digest": p.digest })))
}

/// `DELETE /api/agents/{id}/plugins/{pid}`
pub async fn remove(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, _, name, _, _) = load_installed(&st, &actor, id, pid).await?;
    sqlx::query("DELETE FROM agent_plugins WHERE id = $1").bind(pid).execute(&st.db).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.plugin.remove", &format!("{} · {name}", a.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_values() {
        let vars = vec![Var { name: "A".into(), required: true }, Var { name: "B".into(), required: false }];
        let env = HashMap::from([("A".to_string(), "1".to_string()), ("OLD".to_string(), "x".to_string())]);
        let changes = HashMap::from([("B".to_string(), Some(" 2 ".to_string())), ("A".to_string(), None)]);
        let out = merge_env(env, &changes, &vars);
        assert_eq!(out, HashMap::from([("B".to_string(), "2".to_string())]));
    }
}
