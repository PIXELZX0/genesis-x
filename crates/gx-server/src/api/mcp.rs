//! Testing an agent's MCP servers, and connecting the ones that sign in with OAuth.
//!
//! The OAuth flow: `oauth_start` finds the authorization server, gets a client and
//! returns the URL to open. The authorization server sends the browser back to
//! `oauth_callback`. When that browser is signed in to Genesis X as the person who
//! started (the web panel's window), the callback finishes at once; otherwise (the iOS
//! app's sheet) it hands the state to the app, which finishes with `oauth_finish`, so a
//! sign-in link sent to someone else cannot attach their account to an agent.
use crate::{
    api::agents::load,
    audit::{self, By},
    auth::{own_origin, Actor},
    error::{bad, ApiResult, AppError},
    mcp_oauth::{self as oauth, AuthServer, Client, Grant, Net, Probe},
    rbac::Res,
    runtime::mcp::{McpRow, McpSet, ROW_COLS},
    state::AppState,
    vmops,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use uuid::Uuid;

/// How long a sign-in may take.
const FLOW_MINUTES: i64 = 15;

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The agent's default computer, for stdio servers.
async fn default_vm(st: &AppState, agent: Uuid) -> ApiResult<Option<vmops::Vm>> {
    let vm: Option<Uuid> = sqlx::query_scalar(
        "SELECT av.vm_id FROM agent_vms av JOIN vms v ON v.id = av.vm_id
          WHERE av.agent_id = $1 ORDER BY av.is_default DESC, v.name LIMIT 1",
    )
    .bind(agent)
    .fetch_optional(&st.db)
    .await?;
    Ok(match vm {
        Some(v) => vmops::get(st, v).await.ok(),
        None => None,
    })
}

/// The panel's address as this request reached it (see [`oauth::panel_base`]).
fn base(st: &AppState, headers: &HeaderMap) -> String {
    let get = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let first = |name: &str| get(name).and_then(|v| v.split(',').next()).map(str::trim);
    let origin = own_origin(st, headers).ok().flatten();
    let host = first("x-forwarded-host").or_else(|| get(header::HOST.as_str()));
    oauth::panel_base(&st.cfg.public_url, origin, host, first("x-forwarded-proto"))
}

fn probe_json(base: &str, p: &Probe) -> Value {
    let mut v = serde_json::to_value(p).unwrap_or_default();
    v["redirect_uri"] = json!(oauth::redirect_uri(base));
    v
}

#[derive(Deserialize)]
pub struct TestBody {
    transport: String,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    url: Option<String>,
    /// Environment variables (stdio) or HTTP headers (http).
    #[serde(default)]
    env: HashMap<String, String>,
}

/// Test a server before adding it: does it answer, with how many tools, and how does
/// it want to be signed in to.
pub async fn test(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    req: HeaderMap,
    Json(b): Json<TestBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    match b.transport.as_str() {
        "http" => {
            let url = b.url.as_deref().map(str::trim).filter(|u| u.starts_with("http://") || u.starts_with("https://"));
            let url = url.ok_or_else(|| bad("http servers need an http(s) URL"))?;
            let net = Net::for_server(url, false).await.map_err(bad)?;
            let base = base(&st, &req);
            let p = oauth::probe(&net, url, &b.env, None, &base).await;
            Ok(Json(probe_json(&base, &p)))
        }
        "stdio" => {
            let command = b
                .command
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .ok_or_else(|| bad("stdio servers need a command"))?;
            let vm = default_vm(&st, id).await?.ok_or_else(|| {
                bad("stdio servers run on the agent's default computer; give the agent a computer first")
            })?;
            // A process of its own, stopped afterwards.
            let row = McpRow {
                id: Uuid::new_v4(),
                name: "test".into(),
                transport: "stdio".into(),
                command: Some(command.to_string()),
                args: b.args.clone(),
                url: None,
                env_enc: (!b.env.is_empty()).then(|| st.crypto.seal(&serde_json::to_vec(&b.env).unwrap_or_default())),
                created_by_agent: None,
                oauth_enc: None,
            };
            let rid = row.id;
            let r = McpSet::one(&st, row).check(&st, Some(&vm)).await;
            let stop = gx_proto::vm::VmRequest::McpStop { server: rid.to_string() };
            if let Err(e) = vmops::call(&st, &vm, stop, Duration::from_secs(20)).await {
                tracing::debug!("stopping the test MCP server on {}: {e}", vm.name);
            }
            let auth = if b.env.is_empty() { "none" } else { "env" };
            Ok(Json(match r {
                Ok(n) => json!({ "ok": true, "auth": auth, "tools": n, "computer": vm.name }),
                Err(e) => json!({ "ok": false, "auth": auth, "error": e, "computer": vm.name }),
            }))
        }
        _ => Err(bad("transport must be stdio or http")),
    }
}

/// Test a server the agent has, with what is stored for it (its OAuth sign-in too).
pub async fn test_saved(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, mid)): Path<(Uuid, Uuid)>,
    req: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let row: McpRow = sqlx::query_as(&format!("SELECT {ROW_COLS} FROM mcp_servers WHERE id = $1 AND agent_id = $2"))
        .bind(mid)
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("MCP server".into()))?;
    let vm = if row.transport == "stdio" { default_vm(&st, id).await? } else { None };
    let (http, oauth_on, url) = (row.transport == "http", row.oauth_enc.is_some(), row.url.clone());
    let headers: HashMap<String, String> = row
        .env_enc
        .as_ref()
        .and_then(|e| st.crypto.open(e).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let set = McpSet::one(&st, row);
    let auth = match (http, oauth_on, headers.is_empty()) {
        (true, true, _) => "oauth",
        (_, _, false) if http => "headers",
        (_, _, false) => "env",
        _ => "none",
    };
    match set.check(&st, vm.as_ref()).await {
        Ok(n) => Ok(Json(json!({ "ok": true, "auth": auth, "tools": n, "computer": vm.map(|v| v.name) }))),
        Err(e) => {
            // An HTTP server that refuses: say how it wants to be signed in to.
            if let (true, false, Some(url)) = (http, oauth_on, url) {
                if let Ok(net) = Net::for_server(&url, false).await {
                    let base = base(&st, &req);
                    let p = oauth::probe(&net, &url, &headers, None, &base).await;
                    let mut v = probe_json(&base, &p);
                    v["error"] = json!(e);
                    return Ok(Json(v));
                }
            }
            Ok(Json(json!({ "ok": false, "auth": auth, "error": e, "computer": vm.map(|v| v.name) })))
        }
    }
}

/// What a sign-in under way keeps, sealed.
#[derive(Serialize, Deserialize)]
struct Flow {
    name: String,
    url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    verifier: String,
    client: Client,
    server: AuthServer,
    resource: String,
    scope: Option<String>,
    /// The callback the authorization server was told; the code is traded with it.
    /// Flows started before it was kept used the public URL's.
    #[serde(default)]
    redirect_uri: Option<String>,
}

#[derive(Deserialize)]
pub struct OAuthBody {
    /// A new server's name and URL; or `server_id` to sign in again.
    name: Option<String>,
    url: Option<String>,
    /// Extra headers to send with the token.
    #[serde(default)]
    env: HashMap<String, String>,
    server_id: Option<Uuid>,
    /// A client a person registered by hand.
    client_id: Option<String>,
    client_secret: Option<String>,
    scope: Option<String>,
    /// Where to send the browser afterwards: only `genesisx://` (the iOS app).
    return_to: Option<String>,
}

/// Start an OAuth sign-in for a server: returns the URL to open.
pub async fn oauth_start(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    req: HeaderMap,
    Json(b): Json<OAuthBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    if let Some(r) = &b.return_to {
        if !oauth::allowed_return(r) {
            return Err(bad("return_to must be a genesisx:// address"));
        }
    }
    // Signing in again keeps the server's URL, headers and (same issuer) client.
    let mut old: Option<Grant> = None;
    let (name, url, headers) = match b.server_id {
        Some(sid) => {
            let row: McpRow =
                sqlx::query_as(&format!("SELECT {ROW_COLS} FROM mcp_servers WHERE id = $1 AND agent_id = $2"))
                    .bind(sid)
                    .bind(id)
                    .fetch_optional(&st.db)
                    .await?
                    .ok_or_else(|| AppError::NotFound("MCP server".into()))?;
            if row.transport != "http" {
                return Err(bad("only HTTP servers sign in with OAuth"));
            }
            old = row
                .oauth_enc
                .as_ref()
                .and_then(|e| st.crypto.open(e).ok())
                .and_then(|b| serde_json::from_slice(&b).ok());
            let headers = row
                .env_enc
                .as_ref()
                .and_then(|e| st.crypto.open(e).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            (row.name, row.url.unwrap_or_default(), headers)
        }
        None => {
            let name = b.name.as_deref().map(str::trim).unwrap_or_default().to_string();
            if !valid_name(&name) {
                return Err(bad("MCP server names use letters, digits, '-' or '_'"));
            }
            let taken: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM mcp_servers WHERE agent_id = $1 AND name = $2")
                .bind(id)
                .bind(&name)
                .fetch_optional(&st.db)
                .await?;
            if taken.is_some() {
                return Err(AppError::Conflict(format!("the agent already has an MCP server named {name}")));
            }
            let url = b.url.as_deref().map(str::trim).unwrap_or_default().to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err(bad("http servers need an http(s) URL"));
            }
            (name, url, b.env.clone())
        }
    };
    let net = Net::for_server(&url, false).await.map_err(bad)?;
    let public = &base(&st, &req);
    let redirect = oauth::redirect_uri(public);
    let p = oauth::probe(&net, &url, &headers, None, public).await;
    if p.ok {
        return Err(bad("the server answers without signing in; add it as it is"));
    }
    let found = p.oauth.ok_or_else(|| {
        bad(format!(
            "the server does not offer OAuth: {}",
            p.error.unwrap_or_else(|| "it gave no sign-in details".into())
        ))
    })?;
    let manual = b.client_id.as_deref().map(str::trim).filter(|c| !c.is_empty());
    // A client from before is reused at the same issuer, for the same callback.
    let legacy = oauth::redirect_uri(&st.cfg.public_url);
    let old =
        old.filter(|g| g.issuer == found.server.issuer && g.redirect_uri.as_deref().unwrap_or(&legacy) == redirect);
    let client = match (manual, old) {
        (Some(cid), _) => oauth::manual_client(&found.server, cid, b.client_secret.as_deref()),
        (None, Some(g)) => Client { client_id: g.client_id, client_secret: g.client_secret, auth_method: g.auth_method },
        (None, None) => match found.registration.as_str() {
            "metadata_document" => Client { client_id: oauth::client_document_url(public), client_secret: None, auth_method: "none".into() },
            "dynamic" => oauth::register(&net, &found.server, public).await.map_err(bad)?,
            _ => {
                return Err(bad(format!(
                    "{} does not register clients by itself: make an OAuth app there with the redirect URL {} and give its client ID",
                    found.server.issuer, redirect
                )))
            }
        },
    };
    let scope = b.scope.as_deref().map(str::trim).map(String::from).unwrap_or_else(|| found.scopes.join(" "));
    let scope = (!scope.is_empty()).then_some(scope);
    let verifier = oauth::random_token(32);
    let state = oauth::random_token(32);
    let auth_url = oauth::authorize_url(
        &found.server,
        &client.client_id,
        &redirect,
        &verifier,
        &state,
        &found.resource,
        scope.as_deref(),
    )
    .map_err(bad)?;
    let flow = Flow {
        name: name.clone(),
        url,
        headers,
        verifier,
        client,
        server: found.server.clone(),
        resource: found.resource,
        scope,
        redirect_uri: Some(redirect),
    };
    sqlx::query("DELETE FROM mcp_oauth_flows WHERE expires_at < now()").execute(&st.db).await?;
    sqlx::query(
        "INSERT INTO mcp_oauth_flows (state, agent_id, server_id, user_id, data_enc, return_to, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(mins => $7))",
    )
    .bind(&state)
    .bind(id)
    .bind(b.server_id)
    .bind(actor.user_id)
    .bind(st.crypto.seal(&serde_json::to_vec(&flow).unwrap_or_default()))
    .bind(&b.return_to)
    .bind(FLOW_MINUTES as i32)
    .execute(&st.db)
    .await?;
    Ok(Json(json!({ "authorize_url": auth_url, "state": state, "issuer": found.server.issuer, "name": name })))
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

type FlowRow = (Uuid, Option<Uuid>, Option<Uuid>, Vec<u8>, Option<Vec<u8>>, Option<String>, bool);
const FLOW_COLS: &str = "agent_id, server_id, user_id, data_enc, code_enc, return_to, expires_at < now()";

/// Where the authorization server sends the browser back.
pub async fn oauth_callback(
    State(st): State<AppState>,
    actor: Result<Actor, AppError>,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let Some(state) = q.state.as_deref().filter(|s| !s.is_empty()) else {
        return page(false, "Sign-in didn't finish", "The authorization server sent no state back.");
    };
    let row: Option<FlowRow> = sqlx::query_as(&format!("SELECT {FLOW_COLS} FROM mcp_oauth_flows WHERE state = $1"))
        .bind(state)
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten();
    let Some((agent, server_id, user, data, _, return_to, expired)) = row else {
        return page(
            false,
            "Sign-in didn't finish",
            "This sign-in has expired or was already used. Start again from the MCP servers tab.",
        );
    };
    let back = |ok: bool, msg: &str| -> Option<Response> {
        let to = return_to.as_deref().filter(|r| oauth::allowed_return(r))?;
        let u =
            oauth::with_query(to, &[("status", if ok { "ok" } else { "error" }), ("state", state), ("message", msg)]);
        Some((StatusCode::SEE_OTHER, [(header::LOCATION, u)]).into_response())
    };
    let forget = || async {
        let _ = sqlx::query("DELETE FROM mcp_oauth_flows WHERE state = $1").bind(state).execute(&st.db).await;
    };
    if expired {
        forget().await;
        let msg = "This sign-in took too long. Start again from the MCP servers tab.";
        return back(false, msg).unwrap_or_else(|| page(false, "Sign-in didn't finish", msg));
    }
    if let Some(e) = &q.error {
        forget().await;
        let msg = match &q.error_description {
            Some(d) => format!("The authorization server answered: {e} ({d})."),
            None => format!("The authorization server answered: {e}."),
        };
        return back(false, &msg).unwrap_or_else(|| page(false, "Sign-in didn't finish", &msg));
    }
    let Some(code) = q.code.as_deref().filter(|c| !c.is_empty()) else {
        forget().await;
        return page(false, "Sign-in didn't finish", "The authorization server sent no code back.");
    };
    // The person who started, signed in in this browser: finish now.
    if let Ok(a) = &actor {
        if Some(a.user_id) == user {
            forget().await;
            let r = finish(&st, a, agent, server_id, &data, code).await;
            return match r {
                Ok(done) => back(true, &done.name)
                    .unwrap_or_else(|| page(true, &format!("{} is connected", done.name), &done.sentence())),
                Err(e) => back(false, &e).unwrap_or_else(|| page(false, "Sign-in didn't finish", &e)),
            };
        }
    }
    // The iOS app's sheet: keep the code for the app, which finishes with its own sign-in.
    if return_to.as_deref().is_some_and(oauth::allowed_return) {
        let sealed = st.crypto.seal(code.as_bytes());
        let _ = sqlx::query("UPDATE mcp_oauth_flows SET code_enc = $2 WHERE state = $1")
            .bind(state)
            .bind(sealed)
            .execute(&st.db)
            .await;
        return back(true, "").unwrap_or_else(|| page(false, "Sign-in didn't finish", "No way back to the app."));
    }
    forget().await;
    page(
        false,
        "Sign-in didn't finish",
        "This browser is not signed in to Genesis X as the person who started the sign-in. Sign in here first, then start again from the MCP servers tab.",
    )
}

#[derive(Deserialize)]
pub struct FinishBody {
    state: String,
}

/// The iOS app finishes a sign-in whose code the callback kept.
pub async fn oauth_finish(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<FinishBody>,
) -> ApiResult<Json<Value>> {
    let row: Option<FlowRow> =
        sqlx::query_as(&format!("DELETE FROM mcp_oauth_flows WHERE state = $1 RETURNING {FLOW_COLS}"))
            .bind(&b.state)
            .fetch_optional(&st.db)
            .await?;
    let (agent, server_id, user, data, code, _, expired) =
        row.ok_or_else(|| bad("this sign-in has expired or was already used"))?;
    if user != Some(actor.user_id) {
        return Err(AppError::Forbidden("someone else started this sign-in".into()));
    }
    if expired {
        return Err(bad("this sign-in took too long; start again"));
    }
    let code = code
        .and_then(|c| st.crypto.open(&c).ok())
        .and_then(|c| String::from_utf8(c).ok())
        .ok_or_else(|| bad("the sign-in has not come back yet"))?;
    let done = finish(&st, &actor, agent, server_id, &data, &code).await.map_err(bad)?;
    Ok(Json(json!({ "id": done.id, "name": done.name, "tools": done.tools })))
}

struct Done {
    id: Uuid,
    name: String,
    agent: String,
    tools: Option<usize>,
}

impl Done {
    fn sentence(&self) -> String {
        match self.tools {
            Some(n) => format!("{} can use its {n} tools now. This window closes by itself.", self.agent),
            None => format!("{} can use it now. This window closes by itself.", self.agent),
        }
    }
}

/// Trade the code for tokens and save them on the server (a new one, or the one
/// signed in to again).
async fn finish(
    st: &AppState,
    actor: &Actor,
    agent: Uuid,
    server_id: Option<Uuid>,
    data: &[u8],
    code: &str,
) -> Result<Done, String> {
    let flow: Flow = st
        .crypto
        .open(data)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or("this sign-in can no longer be read")?;
    let (a, acc) = load(st, actor, agent).await.map_err(|e| e.to_string())?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by).map_err(|e| e.to_string())?;
    let net = Net::for_server(&flow.url, false).await?;
    let redirect = flow.redirect_uri.clone().unwrap_or_else(|| oauth::redirect_uri(&st.cfg.public_url));
    let public = redirect.strip_suffix("/api/mcp/oauth/callback").unwrap_or(&st.cfg.public_url).to_string();
    let base = Grant {
        issuer: flow.server.issuer.clone(),
        token_endpoint: flow.server.token_endpoint.clone(),
        client_id: flow.client.client_id.clone(),
        client_secret: flow.client.client_secret.clone(),
        auth_method: flow.client.auth_method.clone(),
        resource: flow.resource.clone(),
        scope: flow.scope.clone(),
        access_token: String::new(),
        refresh_token: None,
        expires_at: None,
        issued_at: None,
        redirect_uri: Some(redirect.clone()),
    };
    let grant = oauth::exchange(&net, &base, code, &flow.verifier, &redirect).await?;
    let sealed = st.crypto.seal(&serde_json::to_vec(&grant).unwrap_or_default());
    let issuer_host = oauth::host(&grant.issuer);
    let db = |e: sqlx::Error| format!("saving the sign-in failed: {e}");
    let id = match server_id {
        Some(sid) => {
            sqlx::query("UPDATE mcp_servers SET oauth_enc = $3, oauth_issuer = $4, oauth_error = NULL WHERE id = $1 AND agent_id = $2")
                .bind(sid)
                .bind(agent)
                .bind(&sealed)
                .bind(&issuer_host)
                .execute(&st.db)
                .await
                .map_err(db)?;
            sid
        }
        None => {
            let id = Uuid::new_v4();
            let env = (!flow.headers.is_empty())
                .then(|| st.crypto.seal(&serde_json::to_vec(&flow.headers).unwrap_or_default()));
            let r = sqlx::query(
                "INSERT INTO mcp_servers (id, agent_id, name, transport, url, env_enc, oauth_enc, oauth_issuer)
                 VALUES ($1, $2, $3, 'http', $4, $5, $6, $7) ON CONFLICT (agent_id, name) DO NOTHING",
            )
            .bind(id)
            .bind(agent)
            .bind(&flow.name)
            .bind(&flow.url)
            .bind(env)
            .bind(&sealed)
            .bind(&issuer_host)
            .execute(&st.db)
            .await
            .map_err(db)?;
            if r.rows_affected() == 0 {
                return Err(format!("the agent already has an MCP server named {}", flow.name));
            }
            sqlx::query(
                "UPDATE agents SET tools = array_append(tools, 'mcp') WHERE id = $1 AND NOT ('mcp' = ANY(tools))",
            )
            .bind(agent)
            .execute(&st.db)
            .await
            .map_err(db)?;
            id
        }
    };
    let what = if server_id.is_some() { "agent.mcp.oauth" } else { "agent.mcp.add" };
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(actor),
        what,
        &format!("{} · {} · OAuth {issuer_host}", a.name, flow.name),
    )
    .await;
    let p = oauth::probe(&net, &flow.url, &flow.headers, Some(&grant.access_token), &public).await;
    Ok(Done { id, name: flow.name, agent: a.name, tools: p.ok.then_some(p.tools).flatten() })
}

/// The client ID metadata document that authorization servers fetch.
pub async fn client_document(State(st): State<AppState>, req: HeaderMap) -> Json<Value> {
    Json(oauth::client_document(&base(&st, &req)))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The page the sign-in window ends on (designs 112 and 113). It tells the window that
/// opened it, and closes when it worked.
fn page(ok: bool, title: &str, sub: &str) -> Response {
    let (icon, color) = if ok {
        (r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#, "#22C55E")
    } else {
        (r#"<circle cx="12" cy="12" r="10"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/>"#, "#EF4444")
    };
    let msg = serde_json::to_string(&json!({ "type": "gx-mcp-oauth", "ok": ok, "message": sub }))
        .unwrap_or_default()
        .replace('<', "\\u003c");
    let html = format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{t} · Genesis X</title>
<style>html,body{{margin:0;height:100%;background:#0A0A0A;color:#FAFAFA;font:13px/1.5 Geist,ui-sans-serif,system-ui,sans-serif}}
main{{min-height:100%;display:flex;align-items:center;justify-content:center;padding:24px;box-sizing:border-box}}
.card{{width:360px;max-width:100%;box-sizing:border-box;padding:24px;background:#161616;border:1px solid #262626;border-radius:10px;display:flex;flex-direction:column;align-items:center;gap:12px;text-align:center}}
h1{{font-size:16px;font-weight:600;margin:0}}p{{margin:0;color:#A3A3A3}}
button{{font:inherit;font-size:12px;font-weight:500;color:#FAFAFA;background:none;border:1px solid #404040;border-radius:6px;padding:5px 12px;cursor:pointer}}</style></head>
<body><main><div class="card"><svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{icon}</svg>
<h1>{t}</h1><p>{s}</p><button onclick="window.close()">Close window</button></div></main>
<script>try{{window.opener&&window.opener.postMessage({msg},"*")}}catch(e){{}}{close}</script></body></html>"#,
        t = esc(title),
        s = esc(sub),
        close = if ok { "setTimeout(function(){window.close()},1500)" } else { "" },
    );
    let mut r = Html(html).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    r.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:",
        ),
    );
    r
}
