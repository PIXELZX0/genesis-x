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
use crate::{plugins, state::AppState, vmops};
use gx_proto::vm::{Image, VmOutput, VmRequest};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Arc, time::Duration};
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
}

struct Server {
    row: McpRow,
    /// Environment (stdio) or HTTP headers (http).
    env: HashMap<String, String>,
    /// Index of the plugin that declares this server.
    plugin: Option<usize>,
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
        let rows: Vec<McpRow> = sqlx::query_as("SELECT id, name, transport, command, args, url, env_enc FROM mcp_servers WHERE agent_id = $1 ORDER BY name")
            .bind(agent.id)
            .fetch_all(&st.db)
            .await
            .unwrap_or_default();
        let servers = rows
            .into_iter()
            .map(|row| {
                let env = row
                    .env_enc
                    .as_ref()
                    .and_then(|e| st.crypto.open(e).ok())
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
                Server { row, env, plugin: None }
            })
            .collect::<Vec<_>>();
        let mut servers = servers;
        servers.extend(plugin_servers(&plugins));
        McpSet { servers, plugins, ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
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
    async fn tools(&self, st: &AppState, vm: &vmops::Vm, i: usize) -> Result<Vec<Value>, String> {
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
                let tools = self.tools(st, vm, i).await?;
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
                    match self.tools(st, vm, i).await {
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
                let tools = self.tools(st, vm, i).await?;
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

    async fn rpc(&self, st: &AppState, vm: &vmops::Vm, i: usize, msg: Value) -> Result<Value, String> {
        let s = &self.servers[i];
        let resp = match s.row.transport.as_str() {
            "stdio" => {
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
            _ => self.http_rpc(s, msg).await?,
        };
        if let Some(err) = resp.get("error") {
            return Err(format!("MCP error: {}", err["message"].as_str().unwrap_or("unknown")));
        }
        Ok(resp)
    }

    async fn http_post(
        &self,
        s: &Server,
        session: Option<&str>,
        msg: &Value,
    ) -> Result<(Option<String>, Value), String> {
        let url = s.row.url.clone().ok_or("MCP server has no URL")?;
        let mut b = reqwest::Client::new()
            .post(url)
            .timeout(Duration::from_secs(120))
            .header("accept", "application/json, text/event-stream")
            .json(msg);
        for (k, v) in &s.env {
            b = b.header(k, v);
        }
        if let Some(sid) = session {
            b = b.header("mcp-session-id", sid);
        }
        let resp = b.send().await.map_err(|e| format!("MCP server unreachable: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("MCP server returned HTTP {}", resp.status()));
        }
        let sid = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(String::from);
        let is_sse = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("text/event-stream"));
        let body = resp.text().await.map_err(|e| e.to_string())?;
        if msg.get("id").is_none() || body.trim().is_empty() {
            return Ok((sid, Value::Null));
        }
        let v = if is_sse {
            body.lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
                .find(|v| v.get("id") == msg.get("id"))
                .ok_or("no response in MCP event stream")?
        } else {
            serde_json::from_str(&body).map_err(|e| format!("bad MCP response: {e}"))?
        };
        Ok((sid, v))
    }

    async fn http_rpc(&self, s: &Server, msg: Value) -> Result<Value, String> {
        let mut sessions = self.sessions.lock().await;
        if let std::collections::hash_map::Entry::Vacant(slot) = sessions.entry(s.row.id) {
            let init = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "genesis-x", "version": env!("CARGO_PKG_VERSION") } } });
            let (sid, _) = self.http_post(s, None, &init).await?;
            self.http_post(s, sid.as_deref(), &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
                .await?;
            slot.insert(sid);
        }
        let sid = sessions.get(&s.row.id).cloned().flatten();
        drop(sessions);
        Ok(self.http_post(s, sid.as_deref(), &msg).await?.1)
    }

    async fn call(&self, st: &AppState, vm: &vmops::Vm, i: usize, tool: &str, args: Value) -> Result<VmOutput, String> {
        let resp = self
            .rpc(st, vm, i, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": tool, "arguments": args } }))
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

/// The MCP servers of the agent's plugins. Placeholders are filled from the values set
/// at install; for stdio servers the plugin folder is filled in when the server starts.
fn plugin_servers(plugins: &PluginSet) -> Vec<Server> {
    let mut out = Vec::new();
    for (idx, p) in plugins.list.iter().enumerate() {
        for (name, c) in &p.mcp {
            let transport = plugins::transport(c);
            if transport != "stdio" && transport != "http" {
                continue;
            }
            // A stable id per plugin version, so gx-vm restarts the server after an update.
            let mut h = Sha256::new();
            h.update(p.id.as_bytes());
            h.update(name.as_bytes());
            h.update(p.digest.as_bytes());
            let id = Uuid::from_slice(&h.finalize()[..16]).unwrap_or_else(|_| Uuid::new_v4());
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
            };
            let env = if transport == "stdio" {
                strings("env")
            } else {
                // A header whose placeholder was left empty is not sent.
                strings("headers").into_iter().map(|(k, v)| (k, x(&v))).filter(|(_, v)| !v.trim().is_empty()).collect()
            };
            out.push(Server { row, env, plugin: (transport == "stdio").then_some(idx) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{parse, short, Cmd};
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
