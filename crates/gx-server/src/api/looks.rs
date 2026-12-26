//! What the web panel looks like to someone (`crate::looks`): the theme they see, what
//! plugins change and add, and their dashboard. Everyone picks a theme for themselves;
//! admins make themes and pick the one for people who chose none.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    looks::{self, Look, Panel},
    plugins::unbundle,
    rbac::{org_access, OrgRole},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

/// Most themes one organization makes.
const MAX_OWN: i64 = 100;

/// The panel part of a plugin that is on for the whole organization.
struct Installed {
    id: Uuid,
    name: String,
    digest: String,
    panel: Panel,
}

impl Installed {
    /// Where its files are (`file`).
    fn files(&self) -> String {
        format!("/api/plugin-files/{}/{}/", self.id, self.digest)
    }
}

async fn installed(st: &AppState, org: Uuid) -> ApiResult<Vec<Installed>> {
    let rows: Vec<(Uuid, String, String, Value)> = sqlx::query_as(
        "SELECT id, name, digest, panel FROM agent_plugins
         WHERE org_id = $1 AND agent_id IS NULL AND enabled AND panel IS NOT NULL ORDER BY name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let read =
        |(id, name, digest, panel)| Some(Installed { id, name, digest, panel: serde_json::from_value(panel).ok()? });
    Ok(rows.into_iter().filter_map(read).collect())
}

/// The theme with an id (`builtin:light`, `own:<uuid>`, `plugin:<plugin>/<name>`) as the
/// panel takes it. None when it is gone.
async fn theme(st: &AppState, org: Uuid, plugins: &[Installed], id: &str) -> ApiResult<Option<Value>> {
    let mut v = match id.split_once(':') {
        Some(("builtin", name)) => looks::builtin(name).map(|l| looks::served(&l, None)),
        Some(("own", own)) => {
            let row: Option<(Value,)> = match own.parse::<Uuid>() {
                Ok(own) => {
                    sqlx::query_as("SELECT files FROM themes WHERE id = $1 AND org_id = $2")
                        .bind(own)
                        .bind(org)
                        .fetch_optional(&st.db)
                        .await?
                }
                Err(_) => None,
            };
            row.and_then(|(f,)| serde_json::from_value::<Look>(f).ok()).map(|l| looks::served(&l, None))
        }
        Some(("plugin", name)) => name.split_once('/').and_then(|(plugin, name)| {
            let p = plugins.iter().find(|p| p.name == plugin)?;
            Some(looks::served(&p.panel.themes.get(name)?.look, Some(&p.files())))
        }),
        _ => None,
    };
    if let Some(v) = &mut v {
        v["id"] = json!(id);
        // Its frames show pages of the plugin it is from.
        v["plugin"] = json!(id.strip_prefix("plugin:").and_then(|n| n.split_once('/')).map(|(p, _)| p));
    }
    Ok(v)
}

async fn choices(st: &AppState, actor: &Actor, org: Uuid) -> ApiResult<(Option<String>, Option<String>)> {
    let (own, all): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT p.theme, o.theme FROM organizations o LEFT JOIN panel_prefs p ON p.org_id = o.id AND p.user_id = $2
         WHERE o.id = $1",
    )
    .bind(org)
    .bind(actor.user_id)
    .fetch_one(&st.db)
    .await?;
    Ok((own, all))
}

/// `GET /api/orgs/{org}/look`: the theme the signed-in person sees, and what plugins
/// change and add.
pub async fn get(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let plugins = installed(&st, org).await?;
    let (own, all) = choices(&st, &actor, org).await?;
    let mut shown = None;
    for id in [&own, &all].into_iter().flatten() {
        shown = theme(&st, org, &plugins, id).await?;
        if shown.is_some() {
            break;
        }
    }
    let changes: Vec<Value> = plugins
        .iter()
        .filter_map(|p| {
            let mut v = looks::served(p.panel.changes.as_ref()?, Some(&p.files()));
            v["plugin"] = json!(p.name);
            Some(v)
        })
        .collect();
    let mut pages = Vec::new();
    for p in &plugins {
        for (name, page) in &p.panel.pages {
            if page.access == looks::Access::Admin && acc.role < OrgRole::Admin {
                continue;
            }
            pages.push(json!({
                "plugin": p.name, "name": name, "title": page.title, "description": page.description,
                "icon": page.icon, "menu": page.menu, "block": page.block, "height": page.height,
                "src": format!("{}{}", p.files(), page.html),
            }));
        }
    }
    Ok(Json(json!({ "theme": shown, "changes": changes, "pages": pages })))
}

#[derive(Deserialize)]
pub struct Choose {
    /// The signed-in person's theme; null for the organization's.
    #[serde(default, deserialize_with = "crate::api::agents::double")]
    theme: Option<Option<String>>,
    /// The theme of people who chose none (admins); null for the built-in dark one.
    #[serde(default, deserialize_with = "crate::api::agents::double")]
    org_theme: Option<Option<String>>,
}

/// `PUT /api/orgs/{org}/look`
pub async fn choose(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Choose>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    if b.org_theme.is_some() {
        acc.require_admin()?;
    }
    let plugins = installed(&st, org).await?;
    for id in [&b.theme, &b.org_theme].into_iter().flatten().flatten() {
        if theme(&st, org, &plugins, id).await?.is_none() {
            return Err(AppError::NotFound("theme".into()));
        }
    }
    if let Some(t) = &b.theme {
        sqlx::query(
            "INSERT INTO panel_prefs (user_id, org_id, theme) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, org_id) DO UPDATE SET theme = $3",
        )
        .bind(actor.user_id)
        .bind(org)
        .bind(t)
        .execute(&st.db)
        .await?;
    }
    if let Some(t) = &b.org_theme {
        sqlx::query("UPDATE organizations SET theme = $2 WHERE id = $1").bind(org).bind(t).execute(&st.db).await?;
        let what = t.as_deref().unwrap_or("builtin:dark");
        audit::record(&st.db, Some(org), By::User(&actor), "org.theme", what).await;
    }
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/orgs/{org}/themes`: every theme to choose from, and which are chosen.
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let mut out: Vec<Value> = looks::BUILTIN
        .iter()
        .map(|n| {
            let l = looks::builtin(n).unwrap_or_default();
            json!({ "id": format!("builtin:{n}"), "kind": "builtin", "name": n, "colors": looks::colors(&l) })
        })
        .collect();
    let rows: Vec<(Uuid, String, String, Value)> =
        sqlx::query_as("SELECT id, name, description, files FROM themes WHERE org_id = $1 ORDER BY lower(name)")
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    let of = |l: &Look| json!({ "colors": looks::colors(l), "html": l.all.html.is_some() || l.pages.values().any(|f| f.html.is_some()), "pages": l.pages.keys().collect::<Vec<_>>() });
    let mut add = |mut v: Value, l: &Look| {
        for (k, x) in of(l).as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        out.push(v);
    };
    for (id, name, description, files) in rows {
        let l: Look = serde_json::from_value(files).unwrap_or_default();
        add(json!({ "id": format!("own:{id}"), "kind": "own", "name": name, "description": description }), &l);
    }
    for p in installed(&st, org).await? {
        for (n, t) in &p.panel.themes {
            let id = format!("plugin:{}/{n}", p.name);
            add(
                json!({ "id": id, "kind": "plugin", "name": t.title, "description": t.description, "plugin": p.name }),
                &t.look,
            );
        }
    }
    let (own, all) = choices(&st, &actor, org).await?;
    Ok(Json(json!({ "themes": out, "chosen": own, "org_theme": all })))
}

#[derive(Deserialize)]
pub struct Body {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    files: Look,
}

impl Body {
    fn checked(self) -> ApiResult<(String, String, Look)> {
        let name: String = self.name.trim().chars().take(80).collect();
        if name.is_empty() {
            return Err(bad("a theme needs a name"));
        }
        let description = self.description.trim().chars().take(300).collect();
        Ok((name, description, looks::check_own(self.files).map_err(bad)?))
    }
}

fn taken(name: &str) -> impl Fn(sqlx::Error) -> AppError + '_ {
    move |e| match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict(format!("there is already a theme called {name}")),
        other => other,
    }
}

/// `POST /api/orgs/{org}/themes` (admins)
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let (name, description, files) = b.checked()?;
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM themes WHERE org_id = $1").bind(org).fetch_one(&st.db).await?;
    if n >= MAX_OWN {
        return Err(bad(format!("an organization can have at most {MAX_OWN} themes")));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO themes (id, org_id, name, description, files, created_by) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(id)
        .bind(org)
        .bind(&name)
        .bind(&description)
        .bind(crate::runtime::pg_json(&files).map_err(anyhow::Error::from)?)
        .bind(actor.user_id)
        .execute(&st.db)
        .await
        .map_err(taken(&name))?;
    audit::record(&st.db, Some(org), By::User(&actor), "theme.create", &name).await;
    Ok(Json(json!({ "id": id })))
}

/// `POST /api/orgs/{org}/themes/check`: a theme being written, as the panel would take it
/// (for the editor's preview), or what is wrong with it. Stores nothing.
pub async fn check(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(files): Json<Look>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let files = looks::check_own(files).map_err(bad)?;
    Ok(Json(looks::served(&files, None)))
}

/// A theme and its organization; `admin` for changing it.
async fn own(st: &AppState, actor: &Actor, id: Uuid, admin: bool) -> ApiResult<(Uuid, String, String, Value)> {
    let row: Option<(Uuid, String, String, Value)> =
        sqlx::query_as("SELECT org_id, name, description, files FROM themes WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?;
    let row = row.ok_or_else(|| AppError::NotFound("theme".into()))?;
    let acc = org_access(&st.db, actor, row.0).await?;
    if admin {
        acc.require_admin()?;
    }
    Ok(row)
}

/// `GET /api/themes/{id}`: a theme the organization made, with its files.
pub async fn get_own(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (_, name, description, files) = own(&st, &actor, id, false).await?;
    Ok(Json(json!({ "id": id, "name": name, "description": description, "files": files })))
}

/// `PUT /api/themes/{id}`
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (org, ..) = own(&st, &actor, id, true).await?;
    let (name, description, files) = b.checked()?;
    sqlx::query("UPDATE themes SET name = $2, description = $3, files = $4, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(&description)
        .bind(crate::runtime::pg_json(&files).map_err(anyhow::Error::from)?)
        .execute(&st.db)
        .await
        .map_err(taken(&name))?;
    audit::record(&st.db, Some(org), By::User(&actor), "theme.update", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /api/themes/{id}`: people who used it get the organization's theme.
pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, name, ..) = own(&st, &actor, id, true).await?;
    let key = format!("own:{id}");
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE panel_prefs SET theme = NULL WHERE org_id = $1 AND theme = $2")
        .bind(org)
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE organizations SET theme = NULL WHERE id = $1 AND theme = $2")
        .bind(org)
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM themes WHERE id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&st.db, Some(org), By::User(&actor), "theme.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}

// ---- The dashboard ----

/// What is on someone's dashboard, in order. Blocks the panel does not know (of a plugin
/// that is off, say) are kept and not shown.
#[derive(serde::Serialize, Deserialize)]
pub struct Dashboard {
    main: Vec<String>,
    side: Vec<String>,
    /// The box to give an agent a task from.
    #[serde(default = "yes")]
    composer: bool,
}

fn yes() -> bool {
    true
}

impl Dashboard {
    fn check(&self) -> Result<(), &'static str> {
        let all: Vec<&String> = self.main.iter().chain(&self.side).collect();
        if all.len() > 60 {
            return Err("a dashboard has at most 60 blocks");
        }
        if all.iter().any(|b| b.is_empty() || b.len() > 200 || b.chars().any(char::is_control)) {
            return Err("that is not a dashboard block");
        }
        if all.iter().collect::<HashSet<_>>().len() != all.len() {
            return Err("a block can be on the dashboard once");
        }
        Ok(())
    }
}

/// `GET /api/orgs/{org}/dashboard`: null for the standard one.
pub async fn get_dashboard(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let d: Option<Option<Value>> =
        sqlx::query_scalar("SELECT dashboard FROM panel_prefs WHERE user_id = $1 AND org_id = $2")
            .bind(actor.user_id)
            .bind(org)
            .fetch_optional(&st.db)
            .await?;
    Ok(Json(json!(d.flatten())))
}

/// `PUT /api/orgs/{org}/dashboard`: the signed-in person's; null goes back to the standard one.
pub async fn put_dashboard(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Option<Dashboard>>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    if let Some(d) = &b {
        d.check().map_err(bad)?;
    }
    let v = b.map(|d| json!(d));
    sqlx::query(
        "INSERT INTO panel_prefs (user_id, org_id, dashboard) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, org_id) DO UPDATE SET dashboard = $3",
    )
    .bind(actor.user_id)
    .bind(org)
    .bind(&v)
    .execute(&st.db)
    .await?;
    Ok(Json(json!(v)))
}

// ---- Files of plugins ----

type Unpacked = Arc<BTreeMap<String, Vec<u8>>>;

/// Files of the plugins asked for last, by digest.
static FILES: Mutex<Vec<(String, Unpacked)>> = Mutex::new(Vec::new());

fn cached(digest: &str) -> Option<Unpacked> {
    let mut c = FILES.lock().expect("lock");
    let i = c.iter().position(|(d, _)| d == digest)?;
    let hit = c.remove(i);
    let files = hit.1.clone();
    c.push(hit);
    Some(files)
}

/// What a file may do when a browser opens it: its scripts run in an origin of their own,
/// so they reach neither the panel nor the API with the person's session.
const CSP: &str = "sandbox allow-scripts allow-forms allow-popups allow-modals allow-downloads";

/// `GET /api/plugin-files/{plugin}/{digest}/{path}`: a file of a plugin that adds to the
/// panel. Without sign-in: a sandboxed page has none to show, and what plugins are made of
/// is public (settings are not in there). The address changes with the plugin's version.
pub async fn file(
    State(st): State<AppState>,
    Path((id, digest, path)): Path<(Uuid, String, String)>,
) -> ApiResult<Response> {
    let gone = || AppError::NotFound("file".into());
    let (on,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM agent_plugins
         WHERE id = $1 AND digest = $2 AND agent_id IS NULL AND enabled AND panel IS NOT NULL)",
    )
    .bind(id)
    .bind(&digest)
    .fetch_one(&st.db)
    .await?;
    if !on {
        return Err(gone());
    }
    let files = match cached(&digest) {
        Some(f) => f,
        None => {
            let (bundle,): (Vec<u8>,) =
                sqlx::query_as("SELECT bundle FROM agent_plugins WHERE id = $1").bind(id).fetch_one(&st.db).await?;
            let files = tokio::task::spawn_blocking(move || unbundle(&bundle))
                .await
                .map_err(anyhow::Error::from)?
                .map_err(|e| anyhow::anyhow!(e))?;
            let files = Arc::new(files);
            let mut c = FILES.lock().expect("lock");
            c.retain(|(d, _)| *d != digest);
            if c.len() >= 4 {
                c.remove(0);
            }
            c.push((digest, files.clone()));
            files
        }
    };
    let data = files.get(&path).ok_or_else(gone)?.clone();
    let mime = mime_guess::from_path(&path).first_or_octet_stream();
    let mime = if mime.type_() == "text" { format!("{mime}; charset=utf-8") } else { mime.to_string() };
    let head = [
        (header::CONTENT_TYPE, mime.as_str()),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // Its pages have an origin of their own, and load fonts and modules from here.
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
    ];
    Ok((StatusCode::OK, head, data).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_dashboards() {
        let d = |main: &[&str], side: &[&str]| Dashboard {
            main: main.iter().map(|s| s.to_string()).collect(),
            side: side.iter().map(|s| s.to_string()).collect(),
            composer: true,
        };
        assert!(d(&["needs", "recent"], &["nodes"]).check().is_ok());
        assert!(d(&["needs"], &["needs"]).check().is_err());
        assert!(d(&[""], &[]).check().is_err());
        assert!(d(&["a\n"], &[]).check().is_err());
    }
}
