//! MCP servers attached to an agent, used through one `mcp` tool with a small command
//! line (`list`, `search`, `info`, `call`). Tool definitions are not loaded into the
//! model's context up front: a server's `tools/list` is fetched only when the agent asks
//! for it, and cached for the rest of the run.
//!
//! `stdio` servers run inside the agent's default VM (gx-vm spawns them and performs the
//! initialize handshake); `http` servers are called from the control plane over
//! Streamable HTTP, so their headers never reach a VM.
//!
//! Servers from the agent's plugins are named `<plugin>:<server>`. A plugin's stdio server
//! may run files of the plugin, so the plugin is unpacked on the VM before it starts.
use super::plugins::PluginSet;
use crate::{mcp_oauth, plugins, state::AppState, vmops};
use gx_proto::vm::{Image, VmOutput, VmRequest};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct McpRow {
    pub id: Uuid,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env_enc: Option<Vec<u8>>,
    /// Set when the agent added the server itself.
    pub created_by_agent: Option<Uuid>,
    /// An OAuth grant, sealed (see `mcp_oauth`).
    pub oauth_enc: Option<Vec<u8>>,
}

/// For servers people added. Connections stay open for the next call only briefly: many
/// servers close theirs after five seconds, and a call that meets one being closed is
/// lost, as sending it again could run its tool twice.
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder().pool_idle_timeout(Duration::from_secs(4)).build().expect("http client")
});

/// The columns of an `McpRow`.
pub const ROW_COLS: &str = "id, name, transport, command, args, url, env_enc, created_by_agent, oauth_enc";

struct Server {
    row: McpRow,
    /// Environment (stdio) or HTTP headers (http).
    env: HashMap<String, String>,
    /// Index of the plugin that declares this server.
    plugin: Option<usize>,
    /// The OAuth grant of a server signed in to with OAuth, refreshed as it expires.
    oauth: Option<Mutex<mcp_oauth::Grant>>,
}

impl Server {
    fn open(st: &AppState, row: McpRow) -> Self {
        let env = row
            .env_enc
            .as_ref()
            .and_then(|e| st.crypto.open(e).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let oauth = row
            .oauth_enc
            .as_ref()
            .and_then(|e| st.crypto.open(e).ok())
            .and_then(|b| serde_json::from_slice::<mcp_oauth::Grant>(&b).ok())
            .map(Mutex::new);
        Server { row, env, plugin: None, oauth }
    }
}

#[derive(Default)]
pub struct McpSet {
    servers: Vec<Server>,
    /// `tools/list` results per server index, fetched on first use.
    tools: Mutex<HashMap<usize, Vec<Value>>>,
    sessions: Mutex<HashMap<Uuid, Option<String>>>,
    plugins: Arc<PluginSet>,
}

pub const USAGE: &str = "Commands:
  list                          list the MCP servers
  list <server>                 list a server's tools, one line each
  search <words>                find tools by name or description across all servers
  info <server> <tool>          show a tool's full description and input schema
  call <server> <tool> [json]   call a tool; arguments are a JSON object after the tool name, or pass them in `args`";

/// A parsed `mcp` command.
#[derive(Debug, PartialEq)]
enum Cmd {
    Help,
    List(Option<String>),
    Search(String),
    Info(String, String),
    Call(String, String, Option<Value>),
}

/// Split off the first whitespace-separated word.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, ""),
    }
}

fn parse(line: &str) -> Result<Cmd, String> {
    let mut line = line.trim();
    // Tolerate a leading program name, as if typed in a shell.
    let (first, rest) = word(line);
    if first == "mcp" {
        line = rest;
    }
    let (verb, rest) = word(line);
    let need = |what: &str| format!("missing {what}\n\n{USAGE}");
    match verb {
        "" | "help" | "--help" | "-h" => Ok(Cmd::Help),
        "list" | "ls" => {
            let (server, _) = word(rest);
            Ok(Cmd::List((!server.is_empty()).then(|| server.to_string())))
        }
        "search" | "find" => {
            if rest.is_empty() {
                return Err(need("search words"));
            }
            Ok(Cmd::Search(rest.to_string()))
        }
        "info" | "schema" | "describe" => {
            let (server, rest) = word(rest);
            let (tool, _) = word(rest);
            if tool.is_empty() {
                return Err(need("<server> <tool>"));
            }
            Ok(Cmd::Info(server.into(), tool.into()))
        }
        "call" | "run" => {
            let (server, rest) = word(rest);
            let (tool, rest) = word(rest);
            if tool.is_empty() {
                return Err(need("<server> <tool>"));
            }
            let mut raw = rest.trim();
            // Shell habit: '{"a":1}'
            if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
                raw = &raw[1..raw.len() - 1];
            }
            let args = if raw.is_empty() {
                None
            } else {
                let v: Value = serde_json::from_str(raw)
                    .map_err(|e| format!("the arguments after the tool name are not valid JSON: {e}"))?;
                if !v.is_object() {
                    return Err("tool arguments must be a JSON object".into());
                }
                Some(v)
            };
            Ok(Cmd::Call(server.into(), tool.into(), args))
        }
        other => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

/// First line of a description, shortened for one-line listings.
fn short(desc: &str) -> String {
    let line = desc.trim().lines().next().unwrap_or("").trim();
    if line.chars().count() <= 120 {
        line.to_string()
    } else {
        format!("{}…", line.chars().take(119).collect::<String>())
    }
}

impl McpSet {
    /// Load the agent's server configurations, and those of its plugins. No server is
    /// contacted here.
    pub async fn load(st: &AppState, agent: &crate::runtime::tools::AgentRow, plugins: Arc<PluginSet>) -> Self {
        let rows: Vec<McpRow> =
            sqlx::query_as(&format!("SELECT {ROW_COLS} FROM mcp_servers WHERE agent_id = $1 ORDER BY name"))
                .bind(agent.id)
                .fetch_all(&st.db)
                .await
                .unwrap_or_default();
        let mut servers = rows.into_iter().map(|row| Server::open(st, row)).collect::<Vec<_>>();
        servers.extend(plugin_servers(&plugins));
        McpSet { servers, plugins, ..Default::default() }
    }

    /// One server the agent has, by row: for testing it.
    pub fn one(st: &AppState, row: McpRow) -> Self {
        McpSet { servers: vec![Server::open(st, row)], ..Default::default() }
    }

    /// Test the first server: list its tools. `vm` is needed for a stdio server.
    pub async fn check(&self, st: &AppState, vm: Option<&vmops::Vm>) -> Result<usize, String> {
        if self.servers.is_empty() {
            return Err("no server".into());
        }
        Ok(self.tools(st, vm, 0).await?.len())
    }

    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    /// One server outside the agent's tools: a plugin channel's bridge or the server of a
    /// plugin's API, declared by
    /// `config` in plugin `idx` of `plugins`. A stdio bridge runs on the VM under the
    /// process name `id`.
    pub fn bridge(plugins: Arc<PluginSet>, idx: usize, id: Uuid, name: &str, config: &Value) -> Option<Self> {
        let p = plugins.list.get(idx)?;
        let server = plugin_server(idx, p, name, config, id)?;
        Some(McpSet { servers: vec![server], plugins, ..Default::default() })
    }

    /// Call a tool of the first server and return its result as JSON: its
    /// `structuredContent`, else its text parsed as JSON (or as a string).
    pub async fn call_json(
        &self,
        st: &AppState,
        vm: Option<&vmops::Vm>,
        tool: &str,
        args: Value,
    ) -> Result<Value, String> {
        if self.servers.is_empty() {
            return Err("no server".into());
        }
        let resp = self
            .rpc(st, vm, 0, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": tool, "arguments": args } }))
            .await?;
        let r = &resp["result"];
        let text: Vec<&str> = r["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["type"] == "text")
            .filter_map(|c| c["text"].as_str())
            .collect();
        let text = text.join("\n");
        if r["isError"].as_bool() == Some(true) {
            return Err(if text.trim().is_empty() { format!("{tool} failed") } else { text });
        }
        if let Some(sc) = r.get("structuredContent").filter(|v| !v.is_null()) {
            return Ok(sc.clone());
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    pub fn server_names(&self) -> Vec<&str> {
        self.servers.iter().map(|s| s.row.name.as_str()).collect()
    }

    fn server(&self, name: &str) -> Result<usize, String> {
        self.servers
            .iter()
            .position(|s| s.row.name == name)
            .ok_or_else(|| format!("no MCP server named {name:?}. Servers: {}", self.server_names().join(", ")))
    }

    /// A server's tools, fetched with `tools/list` (following pagination) on first use.
    async fn tools(&self, st: &AppState, vm: Option<&vmops::Vm>, i: usize) -> Result<Vec<Value>, String> {
        if let Some(t) = self.tools.lock().await.get(&i) {
            return Ok(t.clone());
        }
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        for page in 0..50 {
            let mut msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
            if let Some(c) = &cursor {
                msg["params"] = json!({ "cursor": c });
            }
            let resp = self.rpc(st, vm, i, msg).await?;
            all.extend(resp["result"]["tools"].as_array().cloned().unwrap_or_default());
            cursor = resp["result"]["nextCursor"].as_str().filter(|c| !c.is_empty()).map(String::from);
            if cursor.is_none() || page == 49 {
                break;
            }
        }
        self.tools.lock().await.insert(i, all.clone());
        Ok(all)
    }

    /// Run one `mcp` tool call. `stdio` servers run on `vm`, the agent's default VM.
    pub async fn run(&self, st: &AppState, vm: &vmops::Vm, input: &Value) -> Result<VmOutput, String> {
        if self.servers.is_empty() {
            return Err("this agent has no MCP servers".into());
        }
        let cmd = parse(input["command"].as_str().unwrap_or(""))?;
        match cmd {
            Cmd::Help => Ok(VmOutput::text(format!("Servers: {}\n\n{USAGE}", self.server_names().join(", ")))),
            Cmd::List(None) => {
                let mut s = String::from("MCP servers:\n");
                for srv in &self.servers {
                    s.push_str(&format!("  {} ({})\n", srv.row.name, srv.row.transport));
                }
                s.push_str("\nRun `list <server>` to see a server's tools.");
                Ok(VmOutput::text(s))
            }
            Cmd::List(Some(name)) => {
                let i = self.server(&name)?;
                let tools = self.tools(st, Some(vm), i).await?;
                let mut s = format!("{name}: {} tools\n", tools.len());
                for t in &tools {
                    let d = short(t["description"].as_str().unwrap_or(""));
                    s.push_str(&format!(
                        "  {}{}{}\n",
                        t["name"].as_str().unwrap_or("?"),
                        if d.is_empty() { "" } else { " — " },
                        d
                    ));
                }
                s.push_str(&format!("\nRun `info {name} <tool>` for a tool's input schema."));
                Ok(VmOutput::text(s))
            }
            Cmd::Search(q) => {
                let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
                let mut hits = Vec::new();
                let mut failed = Vec::new();
                for (i, srv) in self.servers.iter().enumerate() {
                    match self.tools(st, Some(vm), i).await {
                        Ok(tools) => {
                            for t in tools {
                                let name = t["name"].as_str().unwrap_or("");
                                let desc = t["description"].as_str().unwrap_or("");
                                let hay = format!("{name} {desc}").to_lowercase();
                                if words.iter().all(|w| hay.contains(w.as_str())) {
                                    hits.push(format!("  {} {} — {}", srv.row.name, name, short(desc)));
                                }
                            }
                        }
                        Err(e) => failed.push(format!("  {}: {e}", srv.row.name)),
                    }
                }
                let mut s = if hits.is_empty() {
                    format!("No tools match {q:?}.\n")
                } else {
                    format!("{} matching tools (server tool — description):\n{}\n", hits.len(), hits.join("\n"))
                };
                if !failed.is_empty() {
                    s.push_str(&format!("\nCould not list:\n{}\n", failed.join("\n")));
                }
                Ok(VmOutput::text(s))
            }
            Cmd::Info(server, tool) => {
                let i = self.server(&server)?;
                let tools = self.tools(st, Some(vm), i).await?;
                let t = tools
                    .iter()
                    .find(|t| t["name"].as_str() == Some(tool.as_str()))
                    .ok_or_else(|| format!("{server} has no tool {tool:?}. Run `list {server}` to see its tools."))?;
                let schema = t.get("inputSchema").cloned().unwrap_or_else(|| json!({ "type": "object" }));
                Ok(VmOutput::text(format!(
                    "{server} {tool}\n\n{}\n\nInput schema:\n{}",
                    t["description"].as_str().unwrap_or("(no description)").trim(),
                    serde_json::to_string_pretty(&schema).unwrap_or_default()
                )))
            }
            Cmd::Call(server, tool, inline) => {
                let args = match (inline, input.get("args").filter(|v| !v.is_null())) {
                    (Some(_), Some(_)) => return Err("give the arguments either inline or in `args`, not both".into()),
                    (Some(v), None) => v,
                    (None, Some(v)) if v.is_object() => v.clone(),
                    (None, Some(_)) => return Err("`args` must be a JSON object".into()),
                    (None, None) => json!({}),
                };
                let i = self.server(&server)?;
                self.call(st, vm, i, &tool, args).await
            }
        }
    }

    async fn rpc(&self, st: &AppState, vm: Option<&vmops::Vm>, i: usize, msg: Value) -> Result<Value, String> {
        let s = &self.servers[i];
        let resp = match s.row.transport.as_str() {
            "stdio" => {
                let vm = vm.ok_or("stdio MCP servers run on the agent's default computer, and it has none")?;
                let (mut command, mut args, mut env) =
                    (s.row.command.clone().unwrap_or_default(), s.row.args.clone(), s.env.clone());
                if let Some(p) = s.plugin {
                    // Fill the plugin-folder placeholders once the plugin is on this VM.
                    let root = self.plugins.root(st, vm, p).await?;
                    let vars = &self.plugins.list[p].env;
                    let x = |v: &str| plugins::expand(v, vars, Some(&root));
                    command = x(&command);
                    args = args.iter().map(|a| x(a)).collect();
                    env = env.iter().map(|(k, v)| (k.clone(), x(v))).collect();
                }
                let req = VmRequest::McpCall { server: s.row.id.to_string(), command, args, env, message: msg };
                let out = vmops::call(st, vm, req, Duration::from_secs(150)).await?;
                if out.is_error {
                    return Err(out.text);
                }
                out.data.unwrap_or(Value::Null)
            }
            _ => self.http_rpc(st, s, msg).await?,
        };
        if let Some(err) = resp.get("error") {
            return Err(format!("MCP error: {}", err["message"].as_str().unwrap_or("unknown")));
        }
        Ok(resp)
    }

    async fn http_post(
        &self,
        st: &AppState,
        s: &Server,
        session: Option<&str>,
        msg: &Value,
    ) -> Result<(Option<String>, Value), String> {
        let url = s.row.url.clone().ok_or("MCP server has no URL")?;
        // A server an agent added is checked on every call (DNS may change) and may not
        // redirect: it must not reach the control plane's own network. It gets a new
        // connection each time, as one kept open would go around the check.
        let client = if s.row.created_by_agent.is_some() {
            public_url(&url).await?;
            reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().map_err(|e| e.to_string())?
        } else {
            HTTP.clone()
        };
        let mut retried = false;
        loop {
            let mut b = client
                .post(&url)
                .timeout(Duration::from_secs(120))
                .header("accept", "application/json, text/event-stream")
                .json(msg);
            for (k, v) in &s.env {
                b = b.header(k, v);
            }
            if s.oauth.is_some() {
                b = b.bearer_auth(self.access_token(st, s, retried).await?);
            }
            if let Some(sid) = session {
                b = b.header("mcp-session-id", sid);
            }
            let resp = b.send().await.map_err(|e| format!("MCP server unreachable: {e}"))?;
            // A token the server no longer takes: refresh it once and send again.
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED && s.oauth.is_some() && !retried {
                retried = true;
                continue;
            }
            if !resp.status().is_success() {
                return Err(match resp.status().as_u16() {
                    401 if s.oauth.is_some() => self.signed_out(st, s, "the server refused the new token").await,
                    401 | 403 => format!(
                        "MCP server returned HTTP {}: it wants to be signed in to. Test it in the agent's MCP servers tab to see how.",
                        resp.status()
                    ),
                    _ => format!("MCP server returned HTTP {}", resp.status()),
                });
            }
            let sid = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(String::from);
            if msg.get("id").is_none() {
                return Ok((sid, Value::Null));
            }
            let id = msg["id"].clone();
            let v = mcp_oauth::read_rpc(resp, &id).await?;
            return Ok((sid, v));
        }
    }

    /// The access token of an OAuth server, refreshed when it is about to expire (or
    /// `force`d after a refusal). The refresh happens under a row lock, and the stored
    /// grant is read first: another run may have refreshed it already, and refresh
    /// tokens are often good for one use only.
    async fn access_token(&self, st: &AppState, s: &Server, force: bool) -> Result<String, String> {
        let Some(m) = &s.oauth else { return Err("no OAuth grant".into()) };
        let mut g = m.lock().await;
        if g.fresh() && !force {
            return Ok(g.access_token.clone());
        }
        let db = |e: sqlx::Error| format!("MCP sign-in: {e}");
        let mut tx = st.db.begin().await.map_err(db)?;
        let stored: Option<(Option<Vec<u8>>,)> =
            sqlx::query_as("SELECT oauth_enc FROM mcp_servers WHERE id = $1 FOR UPDATE")
                .bind(s.row.id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        let stored = stored
            .and_then(|(e,)| e)
            .and_then(|e| st.crypto.open(&e).ok())
            .and_then(|b| serde_json::from_slice::<mcp_oauth::Grant>(&b).ok());
        if let Some(cur) = stored {
            if cur.access_token != g.access_token && cur.fresh() {
                *g = cur;
                return Ok(g.access_token.clone());
            }
            *g = cur;
        }
        let url = s.row.url.clone().unwrap_or_default();
        let net = mcp_oauth::Net::for_server(&url, s.row.created_by_agent.is_some()).await?;
        match mcp_oauth::refresh(&net, &g).await {
            Ok(new) => {
                let sealed = st.crypto.seal(&serde_json::to_vec(&new).unwrap_or_default());
                sqlx::query("UPDATE mcp_servers SET oauth_enc = $2, oauth_error = NULL WHERE id = $1")
                    .bind(s.row.id)
                    .bind(sealed)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
                tx.commit().await.map_err(db)?;
                *g = new;
                Ok(g.access_token.clone())
            }
            Err(e) => {
                drop(tx);
                Err(self.signed_out(st, s, &e).await)
            }
        }
    }

    /// Mark an OAuth server as needing a new sign-in, and say so.
    async fn signed_out(&self, st: &AppState, s: &Server, why: &str) -> String {
        let _ = sqlx::query("UPDATE mcp_servers SET oauth_error = $2 WHERE id = $1")
            .bind(s.row.id)
            .bind(why)
            .execute(&st.db)
            .await;
        format!(
            "the OAuth sign-in for MCP server {} has expired or was revoked ({why}). A person must reconnect it in the agent's MCP servers tab.",
            s.row.name
        )
    }

    async fn http_rpc(&self, st: &AppState, s: &Server, msg: Value) -> Result<Value, String> {
        let mut sessions = self.sessions.lock().await;
        if let std::collections::hash_map::Entry::Vacant(slot) = sessions.entry(s.row.id) {
            let init = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "genesis-x", "version": env!("CARGO_PKG_VERSION") } } });
            let (sid, _) = self.http_post(st, s, None, &init).await?;
            self.http_post(st, s, sid.as_deref(), &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
                .await?;
            slot.insert(sid);
        }
        let sid = sessions.get(&s.row.id).cloned().flatten();
        drop(sessions);
        Ok(self.http_post(st, s, sid.as_deref(), &msg).await?.1)
    }

    async fn call(&self, st: &AppState, vm: &vmops::Vm, i: usize, tool: &str, args: Value) -> Result<VmOutput, String> {
        let resp = self
            .rpc(st, Some(vm), i, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": tool, "arguments": args } }))
            .await?;
        let r = &resp["result"];
        let mut out = VmOutput { is_error: r["isError"].as_bool().unwrap_or(false), ..Default::default() };
        let mut texts = Vec::new();
        for c in r["content"].as_array().cloned().unwrap_or_default() {
            match c["type"].as_str() {
                Some("text") => texts.push(c["text"].as_str().unwrap_or("").to_string()),
                Some("image") => out.images.push(Image {
                    media_type: c["mimeType"].as_str().unwrap_or("image/png").into(),
                    data: c["data"].as_str().unwrap_or("").into(),
                }),
                _ => texts.push(c.to_string()),
            }
        }
        if texts.is_empty() {
            if let Some(sc) = r.get("structuredContent") {
                texts.push(sc.to_string());
            }
        }
        out.text = if texts.is_empty() { "(no content)".into() } else { texts.join("\n") };
        Ok(out)
    }
}

/// Whether an address is on the public internet (not loopback, private, link-local,
/// shared, multicast or reserved).
fn public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || v.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return public_ip(IpAddr::V4(v4));
            }
            let s = v.segments();
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x64 && s[1] == 0xff9b))
        }
    }
}

/// Refuse a URL unless it is http(s) and every address its host resolves to is public.
pub async fn public_url(url: &str) -> Result<(), String> {
    public_addrs(url).await.map(drop).map_err(|e| {
        if e.ends_with(NOT_PUBLIC) {
            format!("{e}; servers you add must be on the internet")
        } else {
            e
        }
    })
}

const NOT_PUBLIC: &str = "is not a public address";

/// Get a file from the public internet: its media type and content. Each address on the
/// way is checked and then connected to as checked, so that no name can lead inside.
pub async fn fetch_public(url: &str, max: usize) -> Result<(String, Vec<u8>), String> {
    use futures::StreamExt;
    let mut url = url.to_string();
    for _ in 0..4 {
        let (at, host, addrs) = public_addrs(&url).await?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(&host, &addrs)
            .build()
            .map_err(|e| e.to_string())?;
        let r = http.get(at.clone()).send().await.map_err(|e| e.without_url().to_string())?;
        if r.status().is_redirection() {
            let to = r.headers().get("location").and_then(|l| l.to_str().ok()).ok_or("it redirects to nowhere")?;
            url = at.join(to).map_err(|e| format!("it redirects to an invalid URL: {e}"))?.into();
            continue;
        }
        if !r.status().is_success() {
            return Err(format!("the server answered {}", r.status()));
        }
        let kind = r.headers().get("content-type").and_then(|t| t.to_str().ok()).unwrap_or("");
        let kind = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let (mut body, mut parts) = (Vec::new(), r.bytes_stream());
        while let Some(p) = parts.next().await {
            body.extend_from_slice(&p.map_err(|e| e.without_url().to_string())?);
            if body.len() > max {
                return Err(format!("it is larger than {} MB", max >> 20));
            }
        }
        return Ok((kind, body));
    }
    Err("it redirects too often".into())
}

/// The addresses of an http(s) URL's host, when all of them are public.
async fn public_addrs(url: &str) -> Result<(reqwest::Url, String, Vec<std::net::SocketAddr>), String> {
    let u = reqwest::Url::parse(url).map_err(|e| format!("invalid URL: {e}"))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err("the URL must be http or https".into());
    }
    let host = u.host_str().ok_or("the URL has no host")?.trim_matches(['[', ']']).to_string();
    let port = u.port_or_known_default().unwrap_or(443);
    let addrs: Vec<std::net::SocketAddr> = match host.parse::<std::net::IpAddr>() {
        Ok(ip) => vec![(ip, port).into()],
        Err(_) => tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| format!("cannot resolve {host}: {e}"))?
            .collect(),
    };
    if addrs.is_empty() || !addrs.iter().all(|a| public_ip(a.ip())) {
        return Err(format!("{host} {NOT_PUBLIC}"));
    }
    Ok((u, host, addrs))
}

/// MCP servers one agent may have added at a time.
const MAX_OWN: i64 = 20;

/// The `mcp_servers` tool, for agents allowed to add MCP servers to themselves.
pub fn manage_spec() -> gx_llm::ToolSpec {
    gx_llm::ToolSpec {
        name: "mcp_servers".into(),
        description: format!(
            "Manage the MCP servers attached to you. list shows them; add attaches one (usable through the `mcp` tool right away); remove detaches one you added. \
             An http server takes `url` and optional `headers` (e.g. an Authorization header) and must be on the public internet; it is tested before it is added, \
             and one that signs in with OAuth needs a person to connect it in your MCP servers tab. \
             A stdio server takes `command`, `args` and `env` and runs on your default computer, so install what it needs there first. \
             Header and env values are stored encrypted. You may add up to {MAX_OWN}; servers a person added are left alone."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "add", "remove"] },
                "name": { "type": "string", "description": "add/remove: letters, digits, '-' or '_'." },
                "url": { "type": "string", "description": "add (http): the server's Streamable HTTP endpoint." },
                "headers": { "type": "object", "additionalProperties": { "type": "string" }, "description": "add (http): headers sent with each request." },
                "command": { "type": "string", "description": "add (stdio): the program to run, e.g. npx." },
                "args": { "type": "array", "items": { "type": "string" } },
                "env": { "type": "object", "additionalProperties": { "type": "string" }, "description": "add (stdio): environment variables." }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

/// Run `mcp_servers`. Returns the output and whether the agent's servers changed.
pub async fn manage(
    st: &AppState,
    agent: &crate::runtime::tools::AgentRow,
    current: &McpSet,
    args: &Value,
) -> Result<(VmOutput, bool), String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let db = |e: sqlx::Error| format!("MCP servers failed: {e}");
    let by = crate::audit::By::Agent { id: agent.id, name: &agent.name };
    let strings = |k: &str| -> Result<HashMap<String, String>, String> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(HashMap::new()),
            Some(Value::Object(o)) => o
                .iter()
                .map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())).ok_or(format!("{k} must be a string")))
                .collect(),
            Some(_) => Err(format!("{k} must be an object of strings")),
        }
    };
    match s("action").unwrap_or("list") {
        "list" => {
            if current.servers.is_empty() {
                return Ok((VmOutput::text("You have no MCP servers."), false));
            }
            let mut out = String::from("Your MCP servers:\n");
            for srv in &current.servers {
                let r = &srv.row;
                let what = match r.transport.as_str() {
                    "http" => r.url.clone().unwrap_or_default(),
                    _ => format!("{} {}", r.command.as_deref().unwrap_or(""), r.args.join(" ")),
                };
                let who = if srv.plugin.is_some() || r.name.contains(':') {
                    "from a plugin"
                } else if r.created_by_agent == Some(agent.id) {
                    "added by you"
                } else {
                    "added by a person"
                };
                out.push_str(&format!("- {} ({}) · {} · {who}\n", r.name, r.transport, what.trim()));
            }
            Ok((VmOutput::text(out), false))
        }
        "add" => {
            let name = s("name").ok_or("name is required")?;
            if name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err("MCP server names use letters, digits, '-' or '_' (at most 64)".into());
            }
            let (url, command) = (s("url"), s("command"));
            let mut found: Option<mcp_oauth::Probe> = None;
            let (transport, env) = match (url, command) {
                (Some(u), None) => {
                    public_url(u).await?;
                    let headers = strings("headers")?;
                    let net = mcp_oauth::Net::for_server(u, true).await?;
                    let p = mcp_oauth::probe(&net, u, &headers, None, &st.cfg.public_url).await;
                    if !p.ok {
                        return Err(refusal(&p));
                    }
                    found = Some(p);
                    ("http", headers)
                }
                (None, Some(_)) => ("stdio", strings("env")?),
                _ => return Err("give either url (http) or command (stdio)".into()),
            };
            let cmd_args: Vec<String> = match args.get("args") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(a)) => a
                    .iter()
                    .map(|v| v.as_str().map(String::from).ok_or("args must be strings"))
                    .collect::<Result<_, _>>()?,
                Some(_) => return Err("args must be an array of strings".into()),
            };
            let (own,): (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM mcp_servers WHERE agent_id = $1 AND created_by_agent = $1")
                    .bind(agent.id)
                    .fetch_one(&st.db)
                    .await
                    .map_err(db)?;
            if own >= MAX_OWN {
                return Err(format!("you already added {MAX_OWN} MCP servers; remove one first"));
            }
            let enc = (!env.is_empty()).then(|| st.crypto.seal(&serde_json::to_vec(&env).unwrap_or_default()));
            let r = sqlx::query(
                "INSERT INTO mcp_servers (id, agent_id, name, transport, command, args, url, env_enc, created_by_agent)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$2) ON CONFLICT (agent_id, name) DO NOTHING",
            )
            .bind(Uuid::new_v4())
            .bind(agent.id)
            .bind(name)
            .bind(transport)
            .bind(command)
            .bind(&cmd_args)
            .bind(url)
            .bind(enc)
            .execute(&st.db)
            .await
            .map_err(db)?;
            if r.rows_affected() == 0 {
                return Err(format!("you already have an MCP server named {name}"));
            }
            sqlx::query(
                "UPDATE agents SET tools = array_append(tools, 'mcp') WHERE id = $1 AND NOT ('mcp' = ANY(tools))",
            )
            .bind(agent.id)
            .execute(&st.db)
            .await
            .map_err(db)?;
            crate::audit::record(&st.db, Some(agent.org_id), by, "agent.mcp.add", &format!("{} · {name}", agent.name))
                .await;
            let tested = match found.and_then(|p| p.tools) {
                Some(n) => format!(" It answered with {n} tools."),
                None => String::new(),
            };
            Ok((
                VmOutput::text(format!(
                    "Added MCP server {name} ({transport}).{tested} Use it with the `mcp` tool, e.g. `list {name}`."
                )),
                true,
            ))
        }
        "remove" => {
            let name = s("name").ok_or("name is required")?;
            let row: Option<(Uuid, Option<Uuid>)> =
                sqlx::query_as("SELECT id, created_by_agent FROM mcp_servers WHERE agent_id = $1 AND name = $2")
                    .bind(agent.id)
                    .bind(name)
                    .fetch_optional(&st.db)
                    .await
                    .map_err(db)?;
            let (id, maker) = row.ok_or_else(|| format!("you have no MCP server named {name} that you can remove"))?;
            if maker != Some(agent.id) {
                return Err(format!("{name} was added by a person; you may remove only servers you added"));
            }
            sqlx::query("DELETE FROM mcp_servers WHERE id = $1").bind(id).execute(&st.db).await.map_err(db)?;
            crate::audit::record(
                &st.db,
                Some(agent.org_id),
                by,
                "agent.mcp.remove",
                &format!("{} · {name}", agent.name),
            )
            .await;
            Ok((VmOutput::text(format!("Removed MCP server {name}.")), true))
        }
        other => Err(format!("unknown action {other:?}: use list, add or remove")),
    }
}

/// Why an agent cannot add an HTTP server the test refused, and what to do instead.
fn refusal(p: &mcp_oauth::Probe) -> String {
    let err = p.error.clone().unwrap_or_default();
    match p.auth.as_str() {
        "oauth" => format!(
            "the server refused without a sign-in ({err}): it signs in with OAuth at {}. You cannot sign in yourself; ask a person to add it in your MCP servers tab, where Test connection, then Connect with OAuth, signs in.",
            p.oauth.as_ref().map(|o| o.server.issuer.as_str()).unwrap_or("its authorization server")
        ),
        "bearer" | "basic" if p.headers_refused => format!("the server refused the headers you gave ({err}); check the token"),
        "bearer" => format!("the server wants a token ({err}): pass it in headers, e.g. {{\"Authorization\": \"Bearer …\"}}"),
        "basic" => format!("the server wants a user name and password ({err}): pass an Authorization: Basic header"),
        _ => format!("the server did not answer as an MCP server: {err}"),
    }
}

/// The MCP servers of the agent's plugins. Placeholders are filled from the values set
/// at install; for stdio servers the plugin folder is filled in when the server starts.
fn plugin_servers(plugins: &PluginSet) -> Vec<Server> {
    let mut out = Vec::new();
    for (idx, p) in plugins.list.iter().enumerate() {
        for (name, c) in &p.mcp {
            // A stable id per plugin version, so gx-vm restarts the server after an update.
            let mut h = Sha256::new();
            h.update(p.id.as_bytes());
            h.update(name.as_bytes());
            h.update(p.digest.as_bytes());
            let id = Uuid::from_slice(&h.finalize()[..16]).unwrap_or_else(|_| Uuid::new_v4());
            out.extend(plugin_server(idx, p, name, c, id));
        }
    }
    out
}

/// One server a plugin declares, as `<plugin>:<name>`.
fn plugin_server(idx: usize, p: &super::plugins::Installed, name: &str, c: &Value, id: Uuid) -> Option<Server> {
    let transport = plugins::transport(c);
    if transport != "stdio" && transport != "http" {
        return None;
    }
    let strings = |k: &str| -> HashMap<String, String> {
        c.get(k)
            .and_then(Value::as_object)
            .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
            .unwrap_or_default()
    };
    let x = |v: &str| plugins::expand(v, &p.env, None);
    let row = McpRow {
        id,
        name: format!("{}:{name}", p.name),
        transport: transport.into(),
        command: c.get("command").and_then(Value::as_str).map(String::from),
        args: c
            .get("args")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default(),
        url: c.get("url").and_then(Value::as_str).map(x),
        env_enc: None,
        created_by_agent: None,
        oauth_enc: None,
    };
    let env = if transport == "stdio" {
        strings("env")
    } else {
        // A header whose placeholder was left empty is not sent.
        strings("headers").into_iter().map(|(k, v)| (k, x(&v))).filter(|(_, v)| !v.trim().is_empty()).collect()
    };
    Some(Server { row, env, plugin: (transport == "stdio").then_some(idx), oauth: None })
}

#[cfg(test)]
mod tests {
    use super::{parse, public_ip, short, Cmd};

    #[test]
    fn only_public_addresses() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "140.82.112.3", "2606:4700::1111"] {
            assert!(public_ip(ip.parse().unwrap()), "{ip}");
        }
    }
    use serde_json::json;

    #[test]
    fn parses_commands() {
        assert_eq!(parse("").unwrap(), Cmd::Help);
        assert_eq!(parse("list").unwrap(), Cmd::List(None));
        assert_eq!(parse("mcp ls github").unwrap(), Cmd::List(Some("github".into())));
        assert_eq!(parse("search create  issue").unwrap(), Cmd::Search("create  issue".into()));
        assert_eq!(parse("info github create_issue").unwrap(), Cmd::Info("github".into(), "create_issue".into()));
        assert_eq!(parse("call github whoami").unwrap(), Cmd::Call("github".into(), "whoami".into(), None));
        assert_eq!(
            parse(r#"call github create_issue {"title": "a b", "n": 1}"#).unwrap(),
            Cmd::Call("github".into(), "create_issue".into(), Some(json!({ "title": "a b", "n": 1 })))
        );
        assert_eq!(
            parse(r#"call gh x '{"a":1}'"#).unwrap(),
            Cmd::Call("gh".into(), "x".into(), Some(json!({ "a": 1 })))
        );
    }

    #[test]
    fn rejects_bad_commands() {
        assert!(parse("call github").is_err());
        assert!(parse("info github").is_err());
        assert!(parse("search").is_err());
        assert!(parse("call gh x [1]").is_err());
        assert!(parse("call gh x {oops").is_err());
        assert!(parse("frobnicate").unwrap_err().contains("Commands:"));
    }

    #[test]
    fn shortens_descriptions() {
        assert_eq!(short("  One line.\nMore detail."), "One line.");
        assert_eq!(short(&"x".repeat(200)).chars().count(), 120);
    }
}
