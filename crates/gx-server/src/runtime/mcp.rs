//! MCP servers attached to an agent. `stdio` servers run inside the agent's default VM
//! (gx-guest spawns them and performs the initialize handshake); `http` servers are
//! called from the control plane over Streamable HTTP.
use crate::{state::AppState, vmops};
use gx_llm::ToolSpec;
use gx_proto::guest::{GuestOutput, GuestRequest, Image};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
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
}

struct Tool {
    server: usize,
    name: String,
    spec: ToolSpec,
}

#[derive(Default)]
pub struct McpSet {
    servers: Vec<Server>,
    tools: Vec<Tool>,
    sessions: Mutex<HashMap<Uuid, Option<String>>>,
}

pub fn tool_name(server: &str, tool: &str) -> String {
    let clean = |s: &str| {
        s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect::<String>()
    };
    let mut n = format!("mcp__{}__{}", clean(server), clean(tool));
    n.truncate(64);
    n
}

impl McpSet {
    pub async fn load(st: &AppState, agent: &crate::runtime::tools::AgentRow, vm: &vmops::Vm) -> Self {
        let rows: Vec<McpRow> = sqlx::query_as("SELECT id, name, transport, command, args, url, env_enc FROM mcp_servers WHERE agent_id = $1 ORDER BY name")
            .bind(agent.id)
            .fetch_all(&st.db)
            .await
            .unwrap_or_default();
        let mut set = McpSet::default();
        for row in rows {
            let env = row
                .env_enc
                .as_ref()
                .and_then(|e| st.crypto.open(e).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            set.servers.push(Server { row, env });
        }
        for i in 0..set.servers.len() {
            let name = set.servers[i].row.name.clone();
            match set.rpc(st, vm, i, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await {
                Ok(resp) => {
                    for t in resp["result"]["tools"].as_array().cloned().unwrap_or_default() {
                        let Some(tn) = t["name"].as_str() else { continue };
                        set.tools.push(Tool {
                            server: i,
                            name: tn.to_string(),
                            spec: ToolSpec {
                                name: tool_name(&name, tn),
                                description: format!("[MCP {name}] {}", t["description"].as_str().unwrap_or("")),
                                input_schema: t
                                    .get("inputSchema")
                                    .cloned()
                                    .unwrap_or_else(|| json!({ "type": "object" })),
                            },
                        });
                    }
                }
                Err(e) => tracing::warn!(server = %name, "MCP tools/list failed: {e}"),
            }
        }
        set
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|t| t.spec.clone()).collect()
    }

    async fn rpc(&self, st: &AppState, vm: &vmops::Vm, i: usize, msg: Value) -> Result<Value, String> {
        let s = &self.servers[i];
        let resp = match s.row.transport.as_str() {
            "stdio" => {
                let req = GuestRequest::McpCall {
                    server: s.row.id.to_string(),
                    command: s.row.command.clone().unwrap_or_default(),
                    args: s.row.args.clone(),
                    env: s.env.clone(),
                    message: msg,
                };
                let out = vmops::guest(st, vm, req, Duration::from_secs(150)).await?;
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

    pub async fn call(&self, st: &AppState, vm: &vmops::Vm, name: &str, args: Value) -> Result<GuestOutput, String> {
        let t = self.tools.iter().find(|t| t.spec.name == name).ok_or_else(|| format!("unknown MCP tool {name}"))?;
        let resp = self
            .rpc(st, vm, t.server, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": t.name, "arguments": args } }))
            .await?;
        let r = &resp["result"];
        let mut out = GuestOutput { is_error: r["isError"].as_bool().unwrap_or(false), ..Default::default() };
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

#[cfg(test)]
mod tests {
    #[test]
    fn tool_names_are_sanitized() {
        assert_eq!(super::tool_name("git hub", "create.issue"), "mcp__git_hub__create_issue");
        assert!(super::tool_name(&"x".repeat(80), "t").len() <= 64);
    }
}
