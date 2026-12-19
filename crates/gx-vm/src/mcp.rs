//! Hosts stdio MCP servers inside the VM. The control plane speaks MCP JSON-RPC; this
//! module only relays one message at a time to the right child process.
use gx_proto::vm::VmOutput;
use serde_json::Value;
use std::{collections::HashMap, path::Path, process::Stdio, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
    sync::Mutex,
};

struct Server {
    _child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
}

impl Server {
    async fn send(&mut self, message: &Value) -> anyhow::Result<()> {
        let mut line = serde_json::to_string(message)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    /// Send a message; for requests (with an id) wait for the matching response.
    async fn request(&mut self, message: &Value, name: &str) -> anyhow::Result<Value> {
        self.send(message).await?;
        let Some(id) = message.get("id").cloned() else { return Ok(Value::Null) };
        loop {
            let line = self.stdout.next_line().await?.ok_or_else(|| anyhow::anyhow!("MCP server {name} exited"))?;
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v.get("id") == Some(&id) && (v.get("result").is_some() || v.get("error").is_some()) {
                return Ok(v);
            }
        }
    }
}

#[derive(Default)]
pub struct McpHost {
    servers: Mutex<HashMap<String, Arc<Mutex<Option<Server>>>>>,
}

impl McpHost {
    /// Stop a server's process (dropping it kills the child). True when one was running.
    pub async fn stop(&self, name: &str) -> bool {
        let Some(slot) = self.servers.lock().await.remove(name) else { return false };
        let running = slot.lock().await.take().is_some();
        running
    }

    pub async fn call(
        &self,
        name: &str,
        command: &str,
        args: &[String],
        env: &HashMap<String, String>,
        cwd: &Path,
        message: Value,
    ) -> anyhow::Result<VmOutput> {
        let slot = self.servers.lock().await.entry(name.to_string()).or_default().clone();
        let mut guard = slot.lock().await;
        if guard.is_none() {
            let mut child = tokio::process::Command::new(command)
                .args(args)
                .envs(env)
                .current_dir(cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| anyhow::anyhow!("cannot start MCP server {name} ({command}): {e}"))?;
            let stdin = child.stdin.take().expect("piped");
            let stdout = BufReader::new(child.stdout.take().expect("piped")).lines();
            let mut srv = Server { _child: child, stdin, stdout };
            // Perform the MCP handshake once per process so callers can send requests directly.
            let init = serde_json::json!({ "jsonrpc": "2.0", "id": "gx-init", "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": { "name": "genesis-x", "version": env!("CARGO_PKG_VERSION") } } });
            tokio::time::timeout(Duration::from_secs(60), srv.request(&init, name))
                .await
                .map_err(|_| anyhow::anyhow!("MCP server {name} did not answer initialize"))??;
            srv.send(&serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await?;
            *guard = Some(srv);
        }
        let server = guard.as_mut().expect("server");
        let result = server.request(&message, name);
        match tokio::time::timeout(Duration::from_secs(120), result).await {
            Ok(Ok(v)) => Ok(VmOutput { text: v.to_string(), data: Some(v), ..Default::default() }),
            Ok(Err(e)) => {
                *guard = None;
                Err(e)
            }
            Err(_) => {
                *guard = None;
                anyhow::bail!("MCP server {name} did not answer within 120 s")
            }
        }
    }
}
