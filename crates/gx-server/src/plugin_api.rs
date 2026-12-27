//! HTTP APIs that come from plugins. A plugin declares one with `api` in its manifest:
//! the routes, who may call each, and the server that answers them, an MCP server run like
//! the plugin's other ones (stdio on a computer an admin picks, or http from here).
//! Genesis X serves the routes under `/api/orgs/{org}/plugin-api/{plugin}` and hands each
//! request to the server's one tool:
//!
//! * `request {"method", "path", "route", "params", "query", "query_string", "headers",
//!   "body", "body_base64", "caller", "base_url"}` →
//!   `{"status": 200, "headers": {…}, "body": any JSON or a string, "body_base64"}`.
//!
//! A route with `use` is answered by Genesis X itself (`crate::gateway`) and never public;
//! an API of only such routes needs no server.
//!
//! Only the organization's copy of a plugin serves an API. What keeps this safe:
//!
//! * Callers sign in as for the rest of the API. A route the plugin calls `public` still
//!   needs that until an admin opens it, and one a later version adds is not open.
//! * The server never sees the caller's session cookie or Genesis X API key.
//! * Answers come from the panel's own origin, so they are sandboxed: their scripts run in
//!   an origin of their own, and only headers known to be harmless pass.
use crate::{
    auth::Actor,
    error::{ApiResult, AppError},
    gateway, plugins,
    rbac::org_access,
    runtime::{
        mcp::McpSet,
        plugins::{Installed, PluginSet},
    },
    state::AppState,
    vmops,
};
use axum::{
    body::Body,
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::Duration,
};
use tokio::sync::Semaphore;
use uuid::Uuid;

/// Largest request body handed to a plugin.
const MAX_BODY: usize = 5 << 20;
/// The same for a route Genesis X answers; conversations carry pictures.
const MAX_HOST_BODY: usize = 32 << 20;
/// Longest wait for a request's body.
const BODY_WAIT: Duration = Duration::from_secs(30);
/// Requests one plugin's API works on (or keeps waiting) at a time.
const MAX_IN_FLIGHT: usize = 32;
const MAX_ROUTES: usize = 100;
const MAX_WORKERS: usize = 8;
/// The keys of the declaration that configure its server.
const SERVER_KEYS: &[&str] = &["command", "args", "env", "url", "headers", "type", "transport"];
const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "ANY"];
/// What a plugin's page may do: run scripts, in an origin of its own.
const CSP: &str = "sandbox allow-scripts allow-forms allow-popups allow-modals allow-downloads";

/// Who may call a route.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Anyone in the organization.
    #[default]
    Member,
    /// The organization's owners and admins.
    Admin,
    /// Anyone, once an admin opened it; until then as `Member`.
    Public,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub method: String,
    /// `/contacts/{id}`; a last segment `{*rest}` takes the rest of the path.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub access: Access,
    /// What of Genesis X answers it, instead of the plugin's server.
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub host: Option<gateway::Use>,
}

impl Route {
    /// How the route is named: `POST /webhook`.
    pub fn key(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    /// The path's parameters when `path` (split into decoded segments) matches.
    fn params(&self, path: &[String]) -> Option<Map<String, Value>> {
        let pattern = pattern(&self.path);
        let mut out = Map::new();
        for (i, p) in pattern.iter().enumerate() {
            match segment(p) {
                Segment::Rest(name) => {
                    let rest = path.get(i..).filter(|r| !r.is_empty())?;
                    out.insert(name.into(), json!(rest.join("/")));
                    return Some(out);
                }
                Segment::Param(name) => {
                    out.insert(name.into(), json!(path.get(i)?));
                }
                Segment::Literal(l) => {
                    if path.get(i)? != l {
                        return None;
                    }
                }
            }
        }
        (path.len() == pattern.len()).then_some(out)
    }
}

enum Segment<'a> {
    Literal(&'a str),
    Param(&'a str),
    Rest(&'a str),
}

fn segment(s: &str) -> Segment<'_> {
    match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        Some(n) => n.strip_prefix('*').map_or(Segment::Param(n), Segment::Rest),
        None => Segment::Literal(s),
    }
}

/// The segments of a route's path; none for `/`.
fn pattern(path: &str) -> Vec<&str> {
    path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect()
}

/// A plugin's API as its manifest declares it, checked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Decl {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Processes of a stdio server; each answers one request at a time.
    pub workers: usize,
    pub routes: Vec<Route>,
    /// The server's configuration, as in `mcpServers`; none when every route has `use`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Value>,
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

impl Decl {
    /// Read `api` of a manifest.
    pub fn parse(v: &Value) -> Result<Decl, String> {
        let o = v.as_object().ok_or("`api` must be an object")?;
        let server: Map<String, Value> =
            o.iter().filter(|(k, _)| SERVER_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        let server = Value::Object(server);
        let runs = |k: &str| server.get(k).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty());
        let server = (runs("command") || runs("url")).then_some(server);
        if server.as_ref().is_some_and(|s| !matches!(plugins::transport(s), "stdio" | "http")) {
            return Err("the server of `api` must be a stdio or an http one".into());
        }
        let access = |v: &Value, or: Access| match v.get("access") {
            None | Some(Value::Null) => Ok(or),
            Some(a) => {
                serde_json::from_value(a.clone()).map_err(|_| format!("access is member, admin or public, not {a}"))
            }
        };
        let default = access(v, Access::Member)?;
        let mut routes: Vec<Route> = Vec::new();
        for r in v.get("routes").and_then(Value::as_array).into_iter().flatten() {
            // `"GET /contacts"` is short for `{"method": "GET", "path": "/contacts"}`.
            let (method, path) = match r.as_str() {
                Some(s) => s.trim().split_once(' ').map(|(m, p)| (m.to_string(), p.trim().to_string())),
                None => text(r, "path").map(|p| (text(r, "method").unwrap_or_else(|| "GET".into()), p)),
            }
            .ok_or_else(|| format!("{r} is not a route; use {{\"method\", \"path\"}} or \"GET /path\""))?;
            let route = Route {
                method: if method == "*" { "ANY".into() } else { method.to_uppercase() },
                path,
                description: text(r, "description"),
                access: access(r, default)?,
                host: match r.get("use") {
                    None | Some(Value::Null) => None,
                    Some(u) => Some(
                        serde_json::from_value(u.clone())
                            .map_err(|_| format!("use is {}, not {u}", gateway::Use::NAMES))?,
                    ),
                },
            };
            check_route(&route)?;
            if routes.iter().any(|x| x.key() == route.key()) {
                return Err(format!("the route {} is there twice", route.key()));
            }
            routes.push(route);
        }
        if routes.is_empty() {
            return Err("`api` needs `routes`".into());
        }
        if routes.len() > MAX_ROUTES {
            return Err(format!("`api` has more than {MAX_ROUTES} routes"));
        }
        if server.is_none() && routes.iter().any(|r| r.host.is_none()) {
            return Err("`api` needs a server: a `command`, or the `url` of an MCP server".into());
        }
        let workers = match v.get("workers") {
            None | Some(Value::Null) => 1,
            Some(n) => n
                .as_u64()
                .filter(|n| (1..=MAX_WORKERS as u64).contains(n))
                .ok_or_else(|| format!("workers must be 1–{MAX_WORKERS}"))? as usize,
        };
        Ok(Decl { title: text(v, "title"), description: text(v, "description"), workers, routes, server })
    }

    pub fn needs_computer(&self) -> bool {
        self.server.as_ref().is_some_and(|s| plugins::transport(s) == "stdio")
    }

    /// The names of the routes that ask to be public.
    pub fn public_routes(&self) -> Vec<String> {
        self.routes.iter().filter(|r| r.access == Access::Public).map(Route::key).collect()
    }

    /// The first route for a request, in the order the plugin lists them. HEAD falls back
    /// to GET. `Err` has the methods the path takes, if any.
    fn find(&self, method: &str, path: &[String]) -> Result<(&Route, Map<String, Value>), Vec<&str>> {
        let on_path: Vec<_> = self.routes.iter().filter_map(|r| Some((r, r.params(path)?))).collect();
        let by = |m: &str| on_path.iter().position(|(r, _)| r.method == m || r.method == "ANY");
        match by(method).or_else(|| (method == "HEAD").then(|| by("GET")).flatten()) {
            Some(i) => Ok(on_path.into_iter().nth(i).expect("found above")),
            None => Err(on_path.iter().map(|(r, _)| r.method.as_str()).collect()),
        }
    }
}

fn check_route(r: &Route) -> Result<(), String> {
    let bad = |why: &str| Err(format!("the route {:?} {why}", r.key()));
    if let Some(u) = r.host {
        if r.method != u.method() {
            return bad(&format!("must be {} for what it uses", u.method()));
        }
        if u.needs_param() && !pattern(&r.path).iter().any(|s| !matches!(segment(s), Segment::Literal(_))) {
            return bad("needs a parameter for the model, such as /v1/models/{*model}");
        }
        if r.access == Access::Public {
            return bad("uses the organization's models, so it cannot be public");
        }
    }
    if !METHODS.contains(&r.method.as_str()) {
        return bad(&format!("has an unknown method; use one of {}", METHODS.join(", ")));
    }
    if !r.path.starts_with('/') || r.path.len() > 200 || r.path.contains("//") {
        return bad("needs a path that starts with /");
    }
    if r.path.len() > 1 && r.path.ends_with('/') {
        return bad("must not end with /");
    }
    let segments = pattern(&r.path);
    let mut names = Vec::new();
    for (i, s) in segments.iter().enumerate() {
        match segment(s) {
            Segment::Literal(l) => {
                if l == "."
                    || l == ".."
                    || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~@:+,;=!$".contains(&b))
                {
                    return bad("has a character a path cannot have; parameters are {name}, for a whole segment");
                }
            }
            Segment::Rest(_) if i + 1 != segments.len() => return bad("has {*rest} before its end"),
            Segment::Param(n) | Segment::Rest(n) => {
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') || names.contains(&n) {
                    return bad("has a parameter without a name of its own (letters, digits and _)");
                }
                names.push(n);
            }
        }
    }
    Ok(())
}

/// What a plugin's API offers, for catalogs.
pub fn summary(d: &Decl) -> Value {
    json!({ "title": d.title, "description": d.description, "routes": d.routes, "needs_computer": d.needs_computer() })
}

/// The API of a plugin installed for the organization, as the panel shows it. `open` has
/// the public routes an admin opened.
pub fn installed_summary(st: &AppState, org: Uuid, plugin: &str, d: &Decl, vm: Option<Uuid>, open: &[String]) -> Value {
    let mut v = summary(d);
    v["base_url"] = json!(base_url(st, org, plugin));
    v["vm_id"] = json!(vm);
    for r in v["routes"].as_array_mut().into_iter().flatten() {
        let key = format!("{} {}", r["method"].as_str().unwrap_or(""), r["path"].as_str().unwrap_or(""));
        r["open"] = json!(r["access"] == "public" && open.contains(&key));
    }
    v
}

fn base_url(st: &AppState, org: Uuid, plugin: &str) -> String {
    format!("{}{}", st.cfg.public_url.trim_end_matches('/'), prefix(org, plugin))
}

fn prefix(org: Uuid, plugin: &str) -> String {
    format!("/api/orgs/{org}/plugin-api/{plugin}")
}

/// Whether a request path is one of a plugin's API (see `auth::scope_allows`).
pub fn is_path(path: &str) -> bool {
    path.starts_with("/api/orgs/") && path.split('/').nth(4) == Some("plugin-api")
}

/// An installed plugin's API and what its server runs with.
pub struct Endpoint {
    plugin: Uuid,
    name: String,
    digest: String,
    decl: Decl,
    vm: Option<Uuid>,
    open: Vec<String>,
    env: HashMap<String, String>,
}

type EndpointRow = (Uuid, String, String, bool, Option<Value>, Option<Uuid>, Vec<String>, Option<Vec<u8>>);
const ENDPOINT_COLS: &str = "id, name, digest, enabled, api, api_vm, api_open, env_enc";

impl Endpoint {
    /// None when the plugin is turned off or has no API.
    fn read(st: &AppState, row: EndpointRow) -> Option<Self> {
        let (plugin, name, digest, enabled, api, vm, open, env) = row;
        let decl = serde_json::from_value(api.filter(|_| enabled)?).ok()?;
        let env =
            env.and_then(|e| st.crypto.open(&e).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Some(Endpoint { plugin, name, digest, decl, vm, open, env })
    }

    async fn find(st: &AppState, org: Uuid, plugin: &str) -> sqlx::Result<Option<Self>> {
        let row: Option<EndpointRow> = sqlx::query_as(&format!(
            "SELECT {ENDPOINT_COLS} FROM agent_plugins WHERE org_id = $1 AND agent_id IS NULL AND name = $2"
        ))
        .bind(org)
        .bind(plugin)
        .fetch_optional(&st.db)
        .await?;
        Ok(row.and_then(|r| Self::read(st, r)))
    }

    /// The API of an installed plugin, if it serves one now.
    pub async fn load(st: &AppState, plugin: Uuid) -> sqlx::Result<Option<Self>> {
        let row: Option<EndpointRow> =
            sqlx::query_as(&format!("SELECT {ENDPOINT_COLS} FROM agent_plugins WHERE id = $1 AND agent_id IS NULL"))
                .bind(plugin)
                .fetch_optional(&st.db)
                .await?;
        Ok(row.and_then(|r| Self::read(st, r)))
    }

    /// The process names of its workers. They change with the version, the settings and
    /// the computer, so a change starts new processes.
    fn workers(&self) -> Vec<Uuid> {
        let env: std::collections::BTreeMap<_, _> = self.env.iter().collect();
        let of = |i: usize| {
            let mut h = Sha256::new();
            h.update(b"plugin-api");
            h.update(self.plugin.as_bytes());
            h.update(self.digest.as_bytes());
            h.update(self.vm.unwrap_or_default().as_bytes());
            h.update(serde_json::to_vec(&env).unwrap_or_default());
            h.update(i.to_le_bytes());
            Uuid::from_slice(&h.finalize()[..16]).expect("16 bytes")
        };
        (0..if self.decl.needs_computer() { self.decl.workers } else { 1 }).map(of).collect()
    }

    /// Stop its processes when `now`, the same plugin after a change, runs others.
    pub fn retire(self, st: &AppState, now: Option<&Endpoint>) {
        let ids = self.workers();
        let Some(vm) =
            self.vm.filter(|_| self.decl.needs_computer() && now.map(Endpoint::workers) != Some(ids.clone()))
        else {
            return;
        };
        if now.is_none() {
            SERVERS.lock().expect("lock").remove(&self.plugin);
        }
        let st = st.clone();
        tokio::spawn(async move {
            let Ok(vm) = vmops::get(&st, vm).await else { return };
            for id in ids {
                let stop = gx_proto::vm::VmRequest::McpStop { server: id.to_string() };
                if let Err(e) = vmops::call(&st, &vm, stop, Duration::from_secs(150)).await {
                    tracing::debug!("stopping the API of plugin {} on {}: {e}", self.name, vm.name);
                }
            }
        });
    }

    /// The API's servers, kept between requests so that the plugin's files are looked for
    /// on the computer only once.
    fn servers(&self) -> Result<Arc<Servers>, String> {
        let ids = self.workers();
        let mut all = SERVERS.lock().expect("lock");
        if let Some(s) = all.get(&self.plugin).filter(|s| s.ids == ids) {
            return Ok(s.clone());
        }
        let installed = Installed {
            id: self.plugin,
            name: self.name.clone(),
            digest: self.digest.clone(),
            skills: Vec::new(),
            mcp: Default::default(),
            hooks: Vec::new(),
            env: self.env.clone(),
        };
        let plugins = Arc::new(PluginSet::of(vec![installed]));
        let server = self.decl.server.as_ref().ok_or("it has no server")?;
        let sets = ids
            .iter()
            .map(|id| McpSet::bridge(plugins.clone(), 0, *id, "api", server))
            .collect::<Option<Vec<_>>>()
            .ok_or("its server is neither a stdio nor an http one")?;
        let s = Arc::new(Servers { ids, sets, next: AtomicUsize::new(0), room: Semaphore::new(MAX_IN_FLIGHT) });
        all.insert(self.plugin, s.clone());
        Ok(s)
    }

    /// Have the plugin answer a request.
    async fn answer(&self, st: &AppState, s: &Servers, request: Value) -> Result<Response, Failure> {
        let vm = match (self.decl.needs_computer(), self.vm) {
            (false, _) => None,
            (true, Some(id)) => Some(vmops::get(st, id).await.map_err(|e| Failure::Down(e.to_string()))?),
            (true, None) => {
                return Err(Failure::Down("no computer is set for this API; an admin picks one under Plugins".into()))
            }
        };
        let i = s.next.fetch_add(1, Ordering::Relaxed) % s.sets.len();
        match s.sets[i].call_json(st, vm.as_ref(), "request", request).await {
            Ok(v) => response(v).map_err(Failure::Broken),
            Err(e) => {
                // The plugin's files may be gone from the computer: look again next time.
                let mut all = SERVERS.lock().expect("lock");
                if all.get(&self.plugin).is_some_and(|x| std::ptr::eq(x.as_ref(), s)) {
                    all.remove(&self.plugin);
                }
                Err(Failure::Broken(e))
            }
        }
    }
}

struct Servers {
    ids: Vec<Uuid>,
    /// One per worker.
    sets: Vec<McpSet>,
    next: AtomicUsize,
    room: Semaphore,
}

static SERVERS: LazyLock<Mutex<HashMap<Uuid, Arc<Servers>>>> = LazyLock::new(Default::default);

enum Failure {
    /// The API has nothing to run on (503).
    Down(String),
    /// The plugin failed (502).
    Broken(String),
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// Decode a path segment. None when it is not UTF-8.
fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| hex::decode(h).ok());
        match hex {
            Some(h) => {
                out.extend(h);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The decoded segments of a request path below the API's address. None for one with a
/// `.` or `..`, which no route has.
fn split(path: &str) -> Option<Vec<String>> {
    let path = path.strip_prefix('/').unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.is_empty() {
        return Some(Vec::new());
    }
    path.split('/').map(|s| decode(s).filter(|s| s != "." && s != "..")).collect()
}

/// The request headers a plugin sees: not the ones about the connection, and never the
/// caller's session or Genesis X API key.
fn request_headers(h: &HeaderMap) -> Map<String, Value> {
    const HIDDEN: &[&str] = &[
        "cookie",
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    let mut out: Map<String, Value> = Map::new();
    for (k, v) in h {
        let v = String::from_utf8_lossy(v.as_bytes());
        if HIDDEN.contains(&k.as_str()) || (k == header::AUTHORIZATION && v.contains("gx_live_")) {
            continue;
        }
        match out.get_mut(k.as_str()) {
            Some(Value::String(s)) => {
                s.push_str(", ");
                s.push_str(&v);
            }
            _ => {
                out.insert(k.as_str().into(), json!(v));
            }
        }
    }
    out
}

/// Whether a header of the plugin's answer is passed on. Others could reach beyond the
/// answer: cookies of the panel, CORS with credentials, instructions to a proxy.
fn passes(name: &HeaderName) -> bool {
    const PASSED: &[&str] = &[
        "accept-ranges",
        "access-control-allow-headers",
        "access-control-allow-methods",
        "access-control-allow-origin",
        "access-control-expose-headers",
        "access-control-max-age",
        "allow",
        "cache-control",
        "content-disposition",
        "content-language",
        "content-range",
        "content-type",
        "etag",
        "expires",
        "last-modified",
        "link",
        "location",
        "retry-after",
        "vary",
        "www-authenticate",
        "x-request-id",
        "x-total-count",
    ];
    PASSED.contains(&name.as_str()) || name.as_str().starts_with("x-ratelimit-")
}

/// The HTTP answer from what the plugin's `request` tool returned.
fn response(v: Value) -> Result<Response, String> {
    let o = v.as_object().ok_or("it answered with something other than {status, headers, body}")?;
    if !["status", "headers", "body", "body_base64"].iter().any(|k| o.contains_key(*k)) {
        return Err("it answered with neither a status nor a body".into());
    }
    let status = match o.get("status") {
        None | Some(Value::Null) => StatusCode::OK,
        Some(s) => s
            .as_u64()
            .and_then(|s| u16::try_from(s).ok())
            .filter(|s| (200..600).contains(s))
            .and_then(|s| StatusCode::from_u16(s).ok())
            .ok_or_else(|| format!("it answered with the status {s}"))?,
    };
    let (body, kind) = match (o.get("body_base64").and_then(Value::as_str), o.get("body")) {
        (Some(b), _) => (STANDARD.decode(b).map_err(|_| "its body_base64 is not base64")?, "application/octet-stream"),
        (None, None | Some(Value::Null)) => (Vec::new(), ""),
        (None, Some(Value::String(s))) => (s.clone().into_bytes(), "text/plain; charset=utf-8"),
        (None, Some(v)) => (v.to_string().into_bytes(), "application/json"),
    };
    let mut r = Response::new(Body::from(body));
    *r.status_mut() = status;
    let h = r.headers_mut();
    for (k, v) in o.get("headers").and_then(Value::as_object).into_iter().flatten() {
        let v = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(&v)) {
            if passes(&k) {
                h.insert(k, v);
            }
        }
    }
    if !kind.is_empty() && !h.contains_key(header::CONTENT_TYPE) {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    }
    if !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(r)
}

async fn read_body(body: Body, max: usize) -> Result<axum::body::Bytes, Response> {
    match tokio::time::timeout(BODY_WAIT, axum::body::to_bytes(body, max)).await {
        Ok(Ok(b)) => Ok(b),
        Ok(Err(_)) => Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("the body could not be read, or is larger than {} MB", max >> 20),
        )),
        Err(_) => Err(error(StatusCode::REQUEST_TIMEOUT, "the body took too long")),
    }
}

/// `ANY /api/orgs/{org}/plugin-api/{plugin}/…`: a plugin's API.
pub async fn serve(
    State(st): State<AppState>,
    Path(at): Path<HashMap<String, String>>,
    req: Request,
) -> ApiResult<Response> {
    let (mut parts, body) = req.into_parts();
    let org: Uuid = at.get("org").and_then(|o| o.parse().ok()).ok_or_else(|| AppError::NotFound("API".into()))?;
    let api = Endpoint::find(&st, org, at.get("plugin").map_or("", String::as_str)).await?;
    // Below /api/orgs/{org}/plugin-api/{plugin}, as it was sent.
    let path: String = parts.uri.path().split('/').skip(6).fold(String::new(), |p, s| p + "/" + s);
    let path = if path.is_empty() { "/".to_string() } else { path };
    let found = match (&api, split(&path)) {
        (Some(a), Some(p)) => a.decl.find(parts.method.as_str(), &p),
        _ => Err(Vec::new()),
    };

    // Everyone signs in, but for the routes an admin opened. What is there, and what is
    // not, is for the organization to know.
    let open = match (&api, &found) {
        (Some(a), Ok((r, _))) => r.access == Access::Public && a.open.contains(&r.key()),
        _ => false,
    };
    let mut user = None;
    let caller = if open {
        Value::Null
    } else {
        use axum::extract::FromRequestParts;
        let actor = Actor::from_request_parts(&mut parts, &st).await?;
        let acc = org_access(&st.db, &actor, org).await?;
        if matches!(&found, Ok((r, _)) if r.access == Access::Admin) {
            acc.require_admin()?;
        }
        user = Some(actor.user_id);
        json!({
            "user_id": actor.user_id,
            "name": actor.name,
            "role": if acc.is_admin() { "admin" } else { "member" },
            "via": actor.source(),
        })
    };
    let api = api.as_ref().ok_or_else(|| AppError::NotFound("API".into()))?;
    let (route, params) = match found {
        Ok(f) => f,
        Err(m) if m.is_empty() => return Err(AppError::NotFound("route".into())),
        Err(m) => {
            let mut r = error(StatusCode::METHOD_NOT_ALLOWED, "this route does not take that method");
            if let Ok(v) = HeaderValue::from_str(&m.join(", ")) {
                r.headers_mut().insert(header::ALLOW, v);
            }
            return Ok(r);
        }
    };

    if let (Some(what), Some(user)) = (route.host, user) {
        let body = match read_body(body, MAX_HOST_BODY).await {
            Ok(b) => b,
            Err(r) => return Ok(r),
        };
        let param = params.values().next().and_then(Value::as_str).unwrap_or("");
        let mut r = gateway::answer(&st, org, user, what, param, &body).await;
        if parts.method == Method::HEAD {
            *r.body_mut() = Body::empty();
        }
        return Ok(r);
    }

    let failed = |f: Failure| {
        let (status, why) = match f {
            Failure::Down(e) => (StatusCode::SERVICE_UNAVAILABLE, e),
            Failure::Broken(e) => (StatusCode::BAD_GATEWAY, e),
        };
        tracing::warn!(plugin = %api.name, %org, "plugin API {}: {why}", route.key());
        // Strangers learn that it failed, not why.
        let why = if open { "this API is not working right now".into() } else { format!("plugin {}: {why}", api.name) };
        error(status, &why)
    };
    let servers = match api.servers() {
        Ok(s) => s,
        Err(e) => return Ok(failed(Failure::Broken(e))),
    };
    let Ok(_room) = servers.room.try_acquire() else {
        let mut r = error(StatusCode::SERVICE_UNAVAILABLE, "this API is busy; try again in a moment");
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
        return Ok(r);
    };
    let body = match read_body(body, MAX_BODY).await {
        Ok(b) => b,
        Err(r) => return Ok(r),
    };
    // As text where it is text, byte for byte: webhook signatures are over the exact body.
    // Text with control characters, which JSON writes six times as long, goes as base64.
    let text =
        std::str::from_utf8(&body).ok().filter(|t| !t.bytes().any(|b| b.is_ascii_control() && !b"\t\n\r".contains(&b)));
    let query: HashMap<String, String> = Query::try_from_uri(&parts.uri).map(|Query(q)| q).unwrap_or_default();
    let request = json!({
        "method": parts.method.as_str(),
        "path": path,
        "route": route.key(),
        "params": params,
        "query": query,
        "query_string": parts.uri.query().unwrap_or(""),
        "headers": request_headers(&parts.headers),
        "body": text,
        "body_base64": text.is_none().then(|| STANDARD.encode(&body)),
        "caller": caller,
        "base_url": base_url(&st, org, &api.name),
    });
    let mut r = match api.answer(&st, &servers, request).await {
        Ok(r) => r,
        Err(f) => failed(f),
    };
    if parts.method == Method::HEAD {
        *r.body_mut() = Body::empty();
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(routes: Value) -> Result<Decl, String> {
        Decl::parse(&json!({ "command": "python3", "args": ["${GX_PLUGIN_ROOT}/api.py"], "routes": routes }))
    }

    #[test]
    fn reads_declarations() {
        let d = Decl::parse(&json!({
            "title": "CRM", "url": "https://x.example/mcp", "headers": { "X-Key": "${KEY}" }, "access": "admin", "workers": 3,
            "routes": ["get /contacts", { "path": "/hook", "method": "POST", "access": "public", "description": "In" }]
        }))
        .unwrap();
        assert_eq!((d.routes[0].key().as_str(), d.routes[0].access), ("GET /contacts", Access::Admin));
        assert_eq!(d.public_routes(), ["POST /hook"]);
        assert!(!d.needs_computer() && d.workers == 3);
        // Kept in the database as it is.
        let again: Decl = serde_json::from_value(json!(d)).unwrap();
        assert_eq!((again.routes, again.server), (d.routes, d.server));

        assert!(Decl::parse(&json!({ "routes": ["GET /"] })).unwrap_err().contains("server"));
        assert!(Decl::parse(&json!({ "url": "wss://x", "type": "ws", "routes": ["GET /"] })).is_err());
        assert!(decl(json!([])).is_err());
        for bad in [
            "GET contacts",
            "GET /a/",
            "GET /a//b",
            "FETCH /a",
            "GET /{*r}/a",
            "GET /{a}/{a}",
            "GET /{}",
            "GET /a b",
            "GET /..",
            "GET /x{id}",
            "/a",
        ] {
            assert!(decl(json!([bad])).is_err(), "{bad}");
        }
        assert!(decl(json!(["GET /a", "GET /a"])).unwrap_err().contains("twice"));
        assert!(decl(json!([{ "path": "/a", "access": "everyone" }])).is_err());

        // Routes Genesis X answers need no server, and are never public.
        let host = |r: Value| Decl::parse(&json!({ "routes": [r] }));
        let d = host(json!({ "method": "POST", "path": "/v1/chat/completions", "use": "openai.chat_completions" }))
            .unwrap();
        assert!(d.server.is_none() && !d.needs_computer());
        assert_eq!(json!(d)["routes"][0]["use"], "openai.chat_completions");
        assert!(host(json!({ "path": "/v1/models", "use": "openai.models", "access": "public" })).is_err());
        assert!(host(json!({ "path": "/x", "use": "openai.chat_completions" })).is_err());
        assert!(host(json!({ "path": "/x", "use": "shell" })).is_err());
        assert!(host(json!({ "path": "/v1/models/{*model}", "use": "openai.model" })).is_ok());
        assert!(host(json!({ "path": "/v1/model", "use": "openai.model" })).is_err());
        for (path, u) in [("/v1/responses", "openai.responses"), ("/v1/embeddings", "openai.embeddings")] {
            assert!(host(json!({ "method": "POST", "path": path, "use": u })).is_ok());
        }
    }

    #[test]
    fn finds_routes() {
        let d = decl(json!(["GET /", "GET /a/{id}", "DELETE /a/{id}", "GET /files/{*path}", "* /any"])).unwrap();
        let find = |m: &str, p: &str| match d.find(m, &split(p).unwrap()) {
            Ok((r, params)) => Ok((r.key(), Value::Object(params))),
            Err(m) => Err(m.join(",")),
        };
        assert_eq!(find("GET", "/"), Ok(("GET /".into(), json!({}))));
        assert_eq!(find("GET", "/a/x%2Fy"), Ok(("GET /a/{id}".into(), json!({ "id": "x/y" }))));
        assert_eq!(find("HEAD", "/a/1/"), Ok(("GET /a/{id}".into(), json!({ "id": "1" }))));
        assert_eq!(find("GET", "/files/a/b%20c"), Ok(("GET /files/{*path}".into(), json!({ "path": "a/b c" }))));
        assert_eq!(find("PATCH", "/any"), Ok(("ANY /any".into(), json!({}))));
        assert_eq!(find("POST", "/a/1"), Err("GET,DELETE".into()));
        assert_eq!(find("GET", "/files"), Err("".into()));
        assert_eq!(find("GET", "/a"), Err("".into()));
        assert!(split("/files/../a").is_none() && split("/files/%2e%2E/a").is_none() && split("/%ff").is_none());
    }

    #[test]
    fn hides_credentials_from_the_plugin() {
        let h = |a: &str| {
            let mut h = HeaderMap::new();
            h.insert("cookie", "gx_session=x".parse().unwrap());
            h.insert("authorization", a.parse().unwrap());
            h.append("x-a", "1".parse().unwrap());
            h.append("x-a", "2".parse().unwrap());
            Value::Object(request_headers(&h))
        };
        assert_eq!(h("Bearer gx_live_abc"), json!({ "x-a": "1, 2" }));
        assert_eq!(h("Basic abc"), json!({ "x-a": "1, 2", "authorization": "Basic abc" }));
    }

    #[test]
    fn answers_are_sandboxed() {
        let r = response(json!({ "status": 201, "body": "<script>", "headers": {
            "Content-Type": "text/html", "Set-Cookie": "gx_session=x", "X-Accel-Redirect": "/etc", "Content-Security-Policy": "none",
            "Access-Control-Allow-Credentials": "true", "ETag": "\"1\"", "bad name": "x", "Link": "a\nb" } }))
        .unwrap();
        let h = r.headers();
        assert_eq!(r.status(), 201);
        assert_eq!(h["content-security-policy"], CSP);
        assert_eq!(h["x-content-type-options"], "nosniff");
        assert_eq!(h["content-type"], "text/html");
        assert_eq!(h["etag"], "\"1\"");
        for gone in ["set-cookie", "x-accel-redirect", "access-control-allow-credentials", "link"] {
            assert!(!h.contains_key(gone), "{gone}");
        }
        assert_eq!(response(json!({ "body": { "a": 1 } })).unwrap().headers()["content-type"], "application/json");
        for bad in
            [json!("hi"), json!({}), json!({ "status": 101 }), json!({ "status": "ok" }), json!({ "body_base64": "*" })]
        {
            assert!(response(bad).is_err());
        }
    }

    #[test]
    fn knows_its_paths() {
        assert!(is_path("/api/orgs/x/plugin-api/crm/tasks"));
        assert!(!is_path("/api/orgs/x/plugins") && !is_path("/api/agents/x/plugin-api/tasks"));
    }
}
