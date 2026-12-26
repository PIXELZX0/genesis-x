//! How an HTTP MCP server wants to be signed in to, and OAuth for the ones that use it,
//! as the MCP authorization spec lays out:
//!
//! - A connection test sends `initialize`. A 401 names the server's protected resource
//!   metadata (RFC 9728) in `WWW-Authenticate`, or it is found at the well-known path;
//!   that names the authorization server, whose metadata (RFC 8414 or OpenID Connect
//!   discovery) gives the endpoints. Servers from before RFC 9728 are their own
//!   authorization server.
//! - The client is a client ID metadata document served by Genesis X, a client the
//!   authorization server registers on request (RFC 7591), or one a person made by hand.
//! - Authorization code with PKCE (S256) and the resource indicator (RFC 8707); the
//!   tokens are sealed on the server's row and refreshed shortly before they expire.
//!
//! Every URL a server's answers point at must be public when the server itself is: a
//! public server cannot steer the control plane into its own network.
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

/// The panel's address as the person reached it, which the sign-in must come back to:
/// `GX_PUBLIC_URL` is often left at its default (`http://localhost:8080`), and even when
/// it is set, the session cookie lives only on the address the browser is on.
///
/// `origin` is a browser request's Origin, already checked to be this panel; without
/// one (the iOS app, an authorization server fetching the client document) it is the
/// forwarded or plain Host with the forwarded scheme. The public URL is kept when the
/// request shows nothing usable, or only a loopback host while the public URL names a
/// real one (a proxy that rewrote Host).
pub fn panel_base(public_url: &str, origin: Option<&str>, host: Option<&str>, proto: Option<&str>) -> String {
    let public = public_url.trim_end_matches('/');
    let proto = proto.map(|p| p.trim().to_ascii_lowercase()).filter(|p| p == "http" || p == "https");
    let seen = match origin.filter(|o| *o != "null") {
        Some(o) => Some(o.trim_end_matches('/').to_string()),
        None => host.map(str::trim).filter(|h| !h.is_empty()).map(|h| {
            let public_scheme = public.split_once("://").map_or("http", |(s, _)| s);
            let same_host = host_of(public).is_some_and(|p| p.eq_ignore_ascii_case(h));
            let scheme = proto.as_deref().unwrap_or(if same_host { public_scheme } else { "http" });
            format!("{scheme}://{h}")
        }),
    };
    // Only a bare scheme://host[:port], so nothing a header says ends up in a path or query.
    let seen = seen.filter(|s| {
        let bare = s
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty() && !rest.contains(['/', '?', '#', '@', '\\', ' ']));
        bare && reqwest::Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
    });
    match seen {
        Some(s) if !(loopback(&s) && !loopback(public)) => s,
        _ => public.to_string(),
    }
}

/// `host[:port]` of a URL, as written.
fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty())
}

fn loopback(url: &str) -> bool {
    let Some(h) = reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase)) else {
        return true;
    };
    match h.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback() || ip.is_unspecified(),
        Err(_) => h == "localhost" || h.ends_with(".localhost"),
    }
}

/// The redirect URI registered for every client: the callback route.
pub fn redirect_uri(public_url: &str) -> String {
    format!("{}/api/mcp/oauth/callback", public_url.trim_end_matches('/'))
}

/// The client ID metadata document's URL, which is also the client ID it describes.
pub fn client_document_url(public_url: &str) -> String {
    format!("{}/api/mcp/oauth/client", public_url.trim_end_matches('/'))
}

/// The client ID metadata document (draft-ietf-oauth-client-id-metadata-document).
pub fn client_document(public_url: &str) -> Value {
    json!({
        "client_id": client_document_url(public_url),
        "client_name": "Genesis X",
        "client_uri": public_url.trim_end_matches('/'),
        "redirect_uris": [redirect_uri(public_url)],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    })
}

/// Random bytes as base64url, for states and PKCE verifiers.
pub fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// The S256 code challenge of a PKCE verifier (RFC 7636).
pub fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// One `WWW-Authenticate` challenge: its scheme and parameters.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Challenge {
    pub scheme: String,
    pub params: HashMap<String, String>,
}

/// Parse a `WWW-Authenticate` value (RFC 9110 §11.6.1) into its challenges. Lenient:
/// quoted strings may hold commas and escaped quotes, and token68 values are skipped.
pub fn parse_www_authenticate(v: &str) -> Vec<Challenge> {
    let mut out: Vec<Challenge> = Vec::new();
    let s: Vec<char> = v.chars().collect();
    let mut i = 0;
    let skip_ws = |i: &mut usize| {
        while *i < s.len() && (s[*i].is_whitespace() || s[*i] == ',') {
            *i += 1;
        }
    };
    let token = |i: &mut usize| {
        let start = *i;
        while *i < s.len() && !s[*i].is_whitespace() && s[*i] != ',' && s[*i] != '=' {
            *i += 1;
        }
        s[start..*i].iter().collect::<String>()
    };
    while i < s.len() {
        skip_ws(&mut i);
        if i >= s.len() {
            break;
        }
        let word = token(&mut i);
        let mut j = i;
        while j < s.len() && s[j] == ' ' {
            j += 1;
        }
        if j < s.len() && s[j] == '=' && !out.is_empty() {
            // A parameter of the current challenge.
            i = j + 1;
            while i < s.len() && s[i] == ' ' {
                i += 1;
            }
            let value = if i < s.len() && s[i] == '"' {
                i += 1;
                let mut v = String::new();
                while i < s.len() && s[i] != '"' {
                    if s[i] == '\\' && i + 1 < s.len() {
                        i += 1;
                    }
                    v.push(s[i]);
                    i += 1;
                }
                i += 1;
                v
            } else {
                token(&mut i)
            };
            if let Some(c) = out.last_mut() {
                c.params.insert(word.to_ascii_lowercase(), value);
            }
        } else if !word.is_empty() {
            // A token68 (e.g. `Negotiate abc==`) right after a scheme is not a scheme.
            if j < s.len() && s[j] == '=' {
                while i < s.len() && s[i] != ',' {
                    i += 1;
                }
                continue;
            }
            out.push(Challenge { scheme: word.to_ascii_lowercase(), params: HashMap::new() });
        }
    }
    out
}

/// What a server's authorization server offers, from its metadata.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuthServer {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    #[serde(default)]
    pub client_id_metadata_document_supported: bool,
    #[serde(default)]
    pub token_endpoint_auth_methods: Vec<String>,
    #[serde(default)]
    pub code_challenge_methods: Vec<String>,
}

/// What a connection test found out about an HTTP server's sign-in.
#[derive(Debug, Clone, Serialize, Default)]
pub struct OAuthFound {
    pub server: AuthServer,
    /// The resource to ask tokens for (RFC 8707).
    pub resource: String,
    /// Scopes to ask for: the challenge's, else those the resource lists.
    pub scopes: Vec<String>,
    /// How Genesis X gets a client there: `metadata_document`, `dynamic` or `manual`.
    pub registration: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Probe {
    /// The server answered `initialize`.
    pub ok: bool,
    /// `none`, `headers` (the given headers were accepted), `oauth`, `bearer`, `basic`
    /// or `unknown` (refused without saying how to sign in).
    pub auth: String,
    pub status: Option<u16>,
    pub server_name: Option<String>,
    pub server_version: Option<String>,
    pub tools: Option<usize>,
    pub error: Option<String>,
    /// Headers were given and the server still refused.
    pub headers_refused: bool,
    pub oauth: Option<OAuthFound>,
}

/// Fetches for discovery and token requests. When `strict`, every URL must be public
/// and redirects are not followed.
#[derive(Clone)]
pub struct Net {
    client: reqwest::Client,
    strict: bool,
}

impl Net {
    /// For a server at `url`: strict when `url` is public, or when `always_strict`.
    pub async fn for_server(url: &str, always_strict: bool) -> Result<Self, String> {
        let public = crate::runtime::mcp::public_url(url).await.is_ok();
        if always_strict && !public {
            crate::runtime::mcp::public_url(url).await?;
        }
        let strict = public || always_strict;
        let mut b = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("genesis-x/", env!("CARGO_PKG_VERSION")));
        if strict {
            b = b.redirect(reqwest::redirect::Policy::none());
        }
        Ok(Net { client: b.build().map_err(|e| e.to_string())?, strict })
    }

    async fn check(&self, url: &str) -> Result<(), String> {
        let u = reqwest::Url::parse(url).map_err(|e| format!("invalid URL {url}: {e}"))?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err(format!("{url} is not http(s)"));
        }
        if self.strict {
            crate::runtime::mcp::public_url(url).await?;
        }
        Ok(())
    }

    /// GET a JSON document; None when it is missing or not JSON.
    async fn json(&self, url: &str) -> Option<Value> {
        self.check(url).await.ok()?;
        let r = self.client.get(url).header("accept", "application/json").send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        r.json::<Value>().await.ok().filter(Value::is_object)
    }

    pub async fn post(&self, url: &str) -> Result<reqwest::RequestBuilder, String> {
        self.check(url).await?;
        Ok(self.client.post(url))
    }
}

/// Well-known URLs for `url` with `suffix` (`oauth-protected-resource` and so on): the
/// path-inserted form first, then the root form.
fn well_known(url: &reqwest::Url, suffix: &str) -> Vec<String> {
    let origin = url.origin().ascii_serialization();
    let path = url.path().trim_end_matches('/');
    let mut out = Vec::new();
    if !path.is_empty() {
        out.push(format!("{origin}/.well-known/{suffix}{path}"));
    }
    out.push(format!("{origin}/.well-known/{suffix}"));
    out
}

/// Metadata URLs to try for an authorization server issuer (MCP spec order).
fn auth_server_urls(issuer: &str) -> Vec<String> {
    let Ok(u) = reqwest::Url::parse(issuer) else { return Vec::new() };
    let origin = u.origin().ascii_serialization();
    let path = u.path().trim_end_matches('/');
    if path.is_empty() {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server"),
            format!("{origin}/.well-known/openid-configuration"),
        ]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ]
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn parse_auth_server(v: &Value, issuer: &str) -> Option<AuthServer> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(String::from);
    Some(AuthServer {
        issuer: s("issuer").unwrap_or_else(|| issuer.to_string()),
        authorization_endpoint: s("authorization_endpoint")?,
        token_endpoint: s("token_endpoint")?,
        registration_endpoint: s("registration_endpoint"),
        client_id_metadata_document_supported: v["client_id_metadata_document_supported"].as_bool().unwrap_or(false),
        token_endpoint_auth_methods: strings(&v["token_endpoint_auth_methods_supported"]),
        code_challenge_methods: strings(&v["code_challenge_methods_supported"]),
    })
}

/// The canonical resource URI of an MCP server URL: no fragment, no trailing slash.
pub fn canonical_resource(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(mut u) => {
            u.set_fragment(None);
            let s = u.to_string();
            if u.path() == "/" && u.query().is_none() {
                s.trim_end_matches('/').to_string()
            } else {
                s
            }
        }
        Err(_) => url.to_string(),
    }
}

/// Find the authorization server of the MCP server at `url`, given the challenges of
/// its 401. None when it does not use OAuth (or says nothing findable).
pub async fn discover(net: &Net, url: &str, challenges: &[Challenge], public_url: &str) -> Option<OAuthFound> {
    let u = reqwest::Url::parse(url).ok()?;
    let bearer = challenges.iter().find(|c| c.scheme == "bearer");
    let mut prm_urls = Vec::new();
    if let Some(m) = bearer.and_then(|c| c.params.get("resource_metadata")) {
        prm_urls.push(m.clone());
    }
    prm_urls.extend(well_known(&u, "oauth-protected-resource"));
    let mut prm = None;
    for p in prm_urls {
        if let Some(v) = net.json(&p).await {
            prm = Some(v);
            break;
        }
    }
    let (issuers, resource, resource_scopes) = match &prm {
        Some(v) => (
            strings(&v["authorization_servers"]),
            v["resource"].as_str().map(String::from).unwrap_or_else(|| canonical_resource(url)),
            strings(&v["scopes_supported"]),
        ),
        // Before RFC 9728 the MCP server's origin was its own authorization server.
        None => (vec![u.origin().ascii_serialization()], canonical_resource(url), Vec::new()),
    };
    let mut server = None;
    'found: for issuer in &issuers {
        for m in auth_server_urls(issuer) {
            if let Some(v) = net.json(&m).await {
                if let Some(a) = parse_auth_server(&v, issuer) {
                    server = Some(a);
                    break 'found;
                }
            }
        }
    }
    let server = server?;
    let scopes: Vec<String> = match bearer.and_then(|c| c.params.get("scope")) {
        Some(s) if !s.trim().is_empty() => s.split_whitespace().map(String::from).collect(),
        _ => resource_scopes,
    };
    let registration = if server.client_id_metadata_document_supported && public_url.starts_with("https://") {
        "metadata_document"
    } else if server.registration_endpoint.is_some() {
        "dynamic"
    } else {
        "manual"
    };
    Some(OAuthFound { server, resource, scopes, registration: registration.into() })
}

/// Read one JSON-RPC answer from a Streamable HTTP response (JSON or an event stream).
pub async fn read_rpc(resp: reqwest::Response, id: &Value) -> Result<Value, String> {
    let sse = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.starts_with("text/event-stream"));
    let body = resp.text().await.map_err(|e| e.to_string())?;
    if body.trim().is_empty() {
        return Ok(Value::Null);
    }
    if sse {
        body.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v.get("id") == Some(id))
            .ok_or_else(|| "no response in the MCP event stream".to_string())
    } else {
        serde_json::from_str(&body).map_err(|e| format!("not an MCP answer: {e}"))
    }
}

fn refuses(status: reqwest::StatusCode) -> bool {
    matches!(status, reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN)
}

/// Note in `p` that the server refused with `resp`, and how it wants to be signed in to.
/// `given`: headers or a token were sent.
async fn refused(p: &mut Probe, net: &Net, url: &str, resp: &reqwest::Response, given: bool, public_url: &str) {
    let status = resp.status().as_u16();
    let challenges: Vec<Challenge> = resp
        .headers()
        .get_all("www-authenticate")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(parse_www_authenticate)
        .collect();
    p.ok = false;
    p.status = Some(status);
    p.headers_refused = given;
    p.oauth = discover(net, url, &challenges, public_url).await;
    p.auth = if p.oauth.is_some() {
        "oauth"
    } else if challenges.iter().any(|c| c.scheme == "bearer") {
        "bearer"
    } else if challenges.iter().any(|c| c.scheme == "basic") {
        "basic"
    } else {
        "unknown"
    }
    .into();
    let why = challenges.iter().find_map(|c| c.params.get("error_description").or(c.params.get("error")));
    p.error = Some(match why {
        Some(w) => format!("HTTP {status}: {w}"),
        None => format!("HTTP {status}"),
    });
}

/// Test the HTTP MCP server at `url` with `headers` (and `bearer`, an OAuth access
/// token): does it answer, how many tools, and if it refuses, how it wants to be
/// signed in to.
pub async fn probe(
    net: &Net,
    url: &str,
    headers: &HashMap<String, String>,
    bearer: Option<&str>,
    public_url: &str,
) -> Probe {
    let mut p = Probe::default();
    let send = |msg: Value, sid: Option<String>| {
        let net = net.clone();
        let headers = headers.clone();
        let url = url.to_string();
        let bearer = bearer.map(String::from);
        async move {
            let mut b = net.post(&url).await?.header("accept", "application/json, text/event-stream").json(&msg);
            for (k, v) in &headers {
                b = b.header(k, v);
            }
            if let Some(t) = bearer {
                b = b.bearer_auth(t);
            }
            if let Some(s) = sid {
                b = b.header("mcp-session-id", s);
            }
            b.send().await.map_err(|e| format!("cannot reach the server: {e}"))
        }
    };
    let init = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "genesis-x", "version": env!("CARGO_PKG_VERSION") } } });
    let resp = match send(init, None).await {
        Ok(r) => r,
        Err(e) => {
            p.auth = "unknown".into();
            p.error = Some(e);
            return p;
        }
    };
    let status = resp.status();
    p.status = Some(status.as_u16());
    let given = !headers.is_empty() || bearer.is_some();
    if refuses(status) {
        refused(&mut p, net, url, &resp, given, public_url).await;
        return p;
    }
    if !status.is_success() {
        p.auth = "unknown".into();
        p.error = Some(format!("HTTP {} from the server", status.as_u16()));
        return p;
    }
    let sid = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(String::from);
    let answer = match read_rpc(resp, &json!(0)).await {
        Ok(v) => v,
        Err(e) => {
            p.auth = "unknown".into();
            p.error = Some(e);
            return p;
        }
    };
    if let Some(e) = answer.get("error") {
        p.auth = "unknown".into();
        p.error = Some(format!("MCP error: {}", e["message"].as_str().unwrap_or("unknown")));
        return p;
    }
    p.ok = true;
    p.auth = if bearer.is_some() {
        "oauth"
    } else if headers.is_empty() {
        "none"
    } else {
        "headers"
    }
    .into();
    let info = &answer["result"]["serverInfo"];
    p.server_name = info["name"].as_str().map(String::from);
    p.server_version = info["version"].as_str().map(String::from);
    let _ = send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), sid.clone()).await;
    let mut count = 0;
    let mut cursor: Option<String> = None;
    for _ in 0..20 {
        let mut msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        if let Some(c) = &cursor {
            msg["params"] = json!({ "cursor": c });
        }
        let Ok(r) = send(msg, sid.clone()).await else { break };
        // Some servers greet anyone and ask for the sign-in only here.
        if refuses(r.status()) {
            refused(&mut p, net, url, &r, given, public_url).await;
            break;
        }
        if !r.status().is_success() {
            break;
        }
        let Ok(v) = read_rpc(r, &json!(1)).await else { break };
        count += v["result"]["tools"].as_array().map_or(0, Vec::len);
        cursor = v["result"]["nextCursor"].as_str().filter(|c| !c.is_empty()).map(String::from);
        if cursor.is_none() {
            p.tools = Some(count);
            break;
        }
    }
    p
}

/// An OAuth grant for one MCP server: the client and the tokens. Sealed in
/// `mcp_servers.oauth_enc`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grant {
    pub issuer: String,
    pub token_endpoint: String,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    /// `none`, `client_secret_post` or `client_secret_basic`.
    pub auth_method: String,
    pub resource: String,
    #[serde(default)]
    pub scope: Option<String>,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// When the access token was issued (unix seconds).
    #[serde(default)]
    pub issued_at: Option<i64>,
    /// The redirect URI the client was used with; a client registered for another
    /// address of the panel is not reused. `None` in grants from before it was kept.
    #[serde(default)]
    pub redirect_uri: Option<String>,
}

impl Grant {
    /// The access token is good for a while yet: a minute, or a quarter of its life
    /// when it lives less than four minutes.
    pub fn fresh(&self) -> bool {
        self.fresh_at(chrono::Utc::now().timestamp())
    }

    fn fresh_at(&self, now: i64) -> bool {
        let Some(exp) = self.expires_at else { return true };
        let life = self.issued_at.map_or(3600, |i| (exp - i).max(0));
        exp > now + (life / 4).min(60)
    }
}

/// A client at an authorization server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Client {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub auth_method: String,
}

/// Pick how a client with a secret authenticates at the token endpoint.
fn secret_method(server: &AuthServer, secret: bool) -> String {
    if !secret {
        return "none".into();
    }
    let m = &server.token_endpoint_auth_methods;
    if m.is_empty() || m.iter().any(|x| x == "client_secret_basic") {
        "client_secret_basic".into()
    } else {
        "client_secret_post".into()
    }
}

/// Register a client with the authorization server (RFC 7591).
pub async fn register(net: &Net, server: &AuthServer, public_url: &str) -> Result<Client, String> {
    let endpoint =
        server.registration_endpoint.as_deref().ok_or("the authorization server does not register clients")?;
    let resp = net
        .post(endpoint)
        .await?
        .json(&json!({
            "client_name": "Genesis X",
            "client_uri": public_url.trim_end_matches('/'),
            "redirect_uris": [redirect_uri(public_url)],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }))
        .send()
        .await
        .map_err(|e| format!("client registration failed: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("");
        return Err(format!("{} refused to register a client (HTTP {}) {why}", server.issuer, status.as_u16())
            .trim()
            .to_string());
    }
    let client_id = v["client_id"].as_str().ok_or("the registration answer has no client_id")?.to_string();
    let client_secret = v["client_secret"].as_str().filter(|s| !s.is_empty()).map(String::from);
    let auth_method = match v["token_endpoint_auth_method"].as_str() {
        Some(m @ ("client_secret_post" | "client_secret_basic" | "none")) if client_secret.is_some() || m == "none" => {
            m.to_string()
        }
        _ => secret_method(server, client_secret.is_some()),
    };
    Ok(Client { client_id, client_secret, auth_method })
}

/// A client a person made by hand.
pub fn manual_client(server: &AuthServer, id: &str, secret: Option<&str>) -> Client {
    let secret = secret.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    Client {
        client_id: id.trim().to_string(),
        auth_method: secret_method(server, secret.is_some()),
        client_secret: secret,
    }
}

/// The authorization request URL.
pub fn authorize_url(
    server: &AuthServer,
    client_id: &str,
    redirect: &str,
    verifier: &str,
    state: &str,
    resource: &str,
    scope: Option<&str>,
) -> Result<String, String> {
    let mut u =
        reqwest::Url::parse(&server.authorization_endpoint).map_err(|e| format!("bad authorization endpoint: {e}"))?;
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect)
            .append_pair("code_challenge", &challenge(verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state)
            .append_pair("resource", resource);
        if let Some(s) = scope.map(str::trim).filter(|s| !s.is_empty()) {
            q.append_pair("scope", s);
        }
    }
    Ok(u.to_string())
}

/// Send a token request and turn the answer into a grant.
async fn token_request(net: &Net, base: &Grant, mut form: Vec<(&str, String)>) -> Result<Grant, String> {
    form.push(("resource", base.resource.clone()));
    let mut b = net.post(&base.token_endpoint).await?.header("accept", "application/json");
    match (base.auth_method.as_str(), &base.client_secret) {
        ("client_secret_basic", Some(secret)) => {
            // RFC 6749 §2.3.1: form-encode the ID and secret before Basic.
            let enc = |s: &str| {
                reqwest::Url::parse_with_params("x:", [("v", s)])
                    .map(|u| u.query().unwrap_or("").trim_start_matches("v=").to_string())
                    .unwrap_or_default()
            };
            b = b.basic_auth(enc(&base.client_id), Some(enc(secret)));
        }
        ("client_secret_post", Some(secret)) => {
            form.push(("client_id", base.client_id.clone()));
            form.push(("client_secret", secret.clone()));
        }
        _ => form.push(("client_id", base.client_id.clone())),
    }
    let resp = b.form(&form).send().await.map_err(|e| format!("token request failed: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() || v.get("access_token").is_none() {
        let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("no access token in the answer");
        return Err(format!("{} refused the token request (HTTP {}): {why}", base.issuer, status.as_u16()));
    }
    let mut g = base.clone();
    g.access_token = v["access_token"].as_str().unwrap_or_default().to_string();
    if let Some(r) = v["refresh_token"].as_str() {
        g.refresh_token = Some(r.to_string());
    }
    let now = chrono::Utc::now().timestamp();
    g.issued_at = Some(now);
    g.expires_at =
        v["expires_in"].as_i64().or_else(|| v["expires_in"].as_str().and_then(|s| s.parse().ok())).map(|s| now + s);
    if let Some(s) = v["scope"].as_str() {
        g.scope = Some(s.to_string());
    }
    Ok(g)
}

/// Trade an authorization code for tokens.
pub async fn exchange(net: &Net, base: &Grant, code: &str, verifier: &str, redirect: &str) -> Result<Grant, String> {
    token_request(
        net,
        base,
        vec![
            ("grant_type", "authorization_code".into()),
            ("code", code.into()),
            ("redirect_uri", redirect.into()),
            ("code_verifier", verifier.into()),
        ],
    )
    .await
}

/// Get a new access token with the refresh token.
pub async fn refresh(net: &Net, g: &Grant) -> Result<Grant, String> {
    let r = g.refresh_token.clone().ok_or("there is no refresh token")?;
    token_request(net, g, vec![("grant_type", "refresh_token".into()), ("refresh_token", r)]).await
}

/// `to` with `pairs` added to its query, left as it is otherwise (`genesisx://x` keeps
/// no trailing slash).
pub fn with_query(to: &str, pairs: &[(&str, &str)]) -> String {
    let mut q = reqwest::Url::parse("x:").expect("static URL");
    q.query_pairs_mut().extend_pairs(pairs);
    let sep = if to.contains('?') { '&' } else { '?' };
    format!("{to}{sep}{}", q.query().unwrap_or(""))
}

/// The host (and port) of a URL, to show.
pub fn host(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(u) => match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_string(),
            _ => url.to_string(),
        },
        Err(_) => url.to_string(),
    }
}

/// Only the app's own scheme may be a return address, so the callback is no open redirect.
pub fn allowed_return(to: &str) -> bool {
    to.starts_with("genesisx://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_challenges() {
        let c = parse_www_authenticate(
            r#"Bearer error="invalid_token", error_description="The token, it \"expired\"", resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource", scope="read write""#,
        );
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].scheme, "bearer");
        assert_eq!(c[0].params["error"], "invalid_token");
        assert_eq!(c[0].params["error_description"], r#"The token, it "expired""#);
        assert_eq!(c[0].params["resource_metadata"], "https://mcp.example.com/.well-known/oauth-protected-resource");
        assert_eq!(c[0].params["scope"], "read write");

        let c = parse_www_authenticate(r#"Basic realm="api", Bearer realm=x"#);
        assert_eq!(c.iter().map(|c| c.scheme.as_str()).collect::<Vec<_>>(), ["basic", "bearer"]);
        assert_eq!(c[1].params["realm"], "x");
        assert_eq!(parse_www_authenticate("Bearer")[0].scheme, "bearer");
        let c = parse_www_authenticate("Negotiate abc==, Bearer");
        assert_eq!(c.iter().map(|c| c.scheme.as_str()).collect::<Vec<_>>(), ["negotiate", "bearer"]);
    }

    #[test]
    fn well_known_urls() {
        let u = reqwest::Url::parse("https://mcp.example.com/v1/mcp").unwrap();
        assert_eq!(
            well_known(&u, "oauth-protected-resource"),
            [
                "https://mcp.example.com/.well-known/oauth-protected-resource/v1/mcp",
                "https://mcp.example.com/.well-known/oauth-protected-resource"
            ]
        );
        assert_eq!(
            auth_server_urls("https://auth.example.com/tenant1"),
            [
                "https://auth.example.com/.well-known/oauth-authorization-server/tenant1",
                "https://auth.example.com/.well-known/openid-configuration/tenant1",
                "https://auth.example.com/tenant1/.well-known/openid-configuration"
            ]
        );
        assert_eq!(auth_server_urls("https://auth.example.com/").len(), 2);
    }

    #[test]
    fn canonical_resources() {
        assert_eq!(canonical_resource("https://mcp.example.com/"), "https://mcp.example.com");
        assert_eq!(canonical_resource("https://MCP.example.com/mcp#x"), "https://mcp.example.com/mcp");
    }

    #[test]
    fn pkce_and_authorize_url() {
        // RFC 7636 appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let s = AuthServer {
            authorization_endpoint: "https://auth.example.com/authorize?tenant=1".into(),
            ..Default::default()
        };
        let u = authorize_url(
            &s,
            "abc",
            "https://gx.example.com/api/mcp/oauth/callback",
            "v",
            "st",
            "https://mcp.example.com/mcp",
            Some("read write"),
        )
        .unwrap();
        let u = reqwest::Url::parse(&u).unwrap();
        let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["tenant"], "1");
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["resource"], "https://mcp.example.com/mcp");
        assert_eq!(q["scope"], "read write");
        assert_eq!(q["redirect_uri"], "https://gx.example.com/api/mcp/oauth/callback");
    }

    #[test]
    fn freshness() {
        let g = |issued: i64, exp: i64| Grant {
            issuer: String::new(),
            token_endpoint: String::new(),
            client_id: String::new(),
            client_secret: None,
            auth_method: "none".into(),
            resource: String::new(),
            scope: None,
            access_token: String::new(),
            refresh_token: None,
            expires_at: Some(exp),
            issued_at: Some(issued),
            redirect_uri: None,
        };
        // An hour-long token is renewed in its last minute.
        assert!(g(0, 3600).fresh_at(3500));
        assert!(!g(0, 3600).fresh_at(3550));
        // A 4-second token is usable for its first 3 seconds, not renewed on every call.
        assert!(g(0, 4).fresh_at(2));
        assert!(!g(0, 4).fresh_at(3));
        assert!(Grant { expires_at: None, ..g(0, 0) }.fresh_at(1 << 40));
    }

    #[test]
    fn panel_addresses() {
        let default = "http://localhost:8080";
        // The browser's own address, whatever the public URL says.
        assert_eq!(
            panel_base(default, Some("https://gx.example.com"), Some("gx.example.com"), None),
            "https://gx.example.com"
        );
        assert_eq!(panel_base(default, Some("http://192.168.0.10:8080"), None, None), "http://192.168.0.10:8080");
        assert_eq!(
            panel_base(default, Some("http://localhost:5199"), Some("localhost:5199"), None),
            "http://localhost:5199"
        );
        // The app: Host, with the proxy's scheme.
        assert_eq!(panel_base(default, None, Some("gx.example.com"), Some("https")), "https://gx.example.com");
        assert_eq!(panel_base(default, None, Some("10.0.0.5:8080"), None), "http://10.0.0.5:8080");
        assert_eq!(panel_base("https://gx.example.com/", None, Some("gx.example.com"), None), "https://gx.example.com");
        // A proxy that rewrote Host to the upstream keeps a real public URL.
        assert_eq!(
            panel_base("https://gx.example.com", None, Some("127.0.0.1:8080"), Some("http")),
            "https://gx.example.com"
        );
        assert_eq!(panel_base("https://gx.example.com", None, Some("[::1]:8080"), None), "https://gx.example.com");
        // Nothing usable.
        assert_eq!(panel_base("https://gx.example.com/", None, None, None), "https://gx.example.com");
        assert_eq!(panel_base(default, Some("null"), None, None), default);
        assert_eq!(panel_base(default, None, Some("evil.com/x?y"), None), default);
        assert_eq!(panel_base(default, None, Some("a@evil.com"), None), default);
        assert_eq!(panel_base(default, None, Some("gx.example.com"), Some("javascript")), "http://gx.example.com");
        assert_eq!(
            redirect_uri(&panel_base(default, None, Some("gx.example.com"), Some("https"))),
            "https://gx.example.com/api/mcp/oauth/callback"
        );
    }

    /// A server at a local port: `initialize` answers anyone when `greets`, and the rest
    /// needs `Authorization: Bearer good`.
    async fn token_server(greets: bool, challenge: Option<&'static str>) -> String {
        use axum::{http::HeaderMap, response::IntoResponse, routing::post, Json, Router};
        let answer = move |headers: HeaderMap, Json(m): Json<Value>| async move {
            let hello = m["method"] == "initialize";
            if !(hello && greets) && headers.get("authorization").is_none_or(|a| a != "Bearer good") {
                let mut h = HeaderMap::new();
                if let Some(c) = challenge {
                    h.insert("www-authenticate", c.parse().unwrap());
                }
                return (reqwest::StatusCode::UNAUTHORIZED, h).into_response();
            }
            let result = if hello { json!({ "serverInfo": { "name": "t" } }) } else { json!({ "tools": [{}, {}] }) };
            Json(json!({ "jsonrpc": "2.0", "id": m["id"], "result": result })).into_response()
        };
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, Router::new().route("/mcp", post(answer))).await });
        url
    }

    #[tokio::test]
    async fn finds_how_to_sign_in() {
        let check = |url: String, token: Option<&'static str>| async move {
            let net = Net::for_server(&url, false).await.unwrap();
            let headers = token.map(|t| ("Authorization".to_string(), format!("Bearer {t}"))).into_iter().collect();
            probe(&net, &url, &headers, None, "http://localhost:8080").await
        };
        // Refused at once, or only when it is asked for its tools.
        for greets in [false, true] {
            let url = token_server(greets, Some("Bearer realm=\"x\"")).await;
            let p = check(url.clone(), None).await;
            assert_eq!((p.ok, p.auth.as_str(), p.status, p.headers_refused), (false, "bearer", Some(401), false));
            let p = check(url.clone(), Some("bad")).await;
            assert_eq!((p.ok, p.auth.as_str(), p.headers_refused), (false, "bearer", true));
            let p = check(url, Some("good")).await;
            assert_eq!((p.ok, p.auth.as_str(), p.tools), (true, "headers", Some(2)));
        }
        // No word on how.
        let p = check(token_server(false, None).await, None).await;
        assert_eq!((p.ok, p.auth.as_str(), p.status), (false, "unknown", Some(401)));
    }

    #[test]
    fn return_addresses() {
        assert_eq!(
            with_query("genesisx://mcp-oauth", &[("status", "ok"), ("message", "a b&c")]),
            "genesisx://mcp-oauth?status=ok&message=a+b%26c"
        );
        assert_eq!(host("http://127.0.0.1:19310/as"), "127.0.0.1:19310");
        assert_eq!(host("https://auth.example.com/"), "auth.example.com");
        assert!(allowed_return("genesisx://mcp-oauth"));
        assert!(!allowed_return("https://evil.example.com"));
        assert!(!allowed_return("javascript:alert(1)"));
    }
}
