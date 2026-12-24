//! The node's connection to the control plane: one WebSocket, multiplexing requests
//! (computer lifecycle and gx-vm RPC) and byte streams (terminal / VNC).
use crate::provider::VmProvider;
use base64::Engine;
use futures::{SinkExt, StreamExt};
use gx_proto::{
    node::{Capacity, NodeOp, NodeToServer, ServerToNode, StreamTarget},
    vm::{VmOutput, VmRequest},
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::tungstenite::Message;

pub struct Config {
    pub server: String,
    pub token: String,
    pub name: String,
    pub labels: HashMap<String, String>,
    pub capacity: Capacity,
    /// Release reported to the control plane.
    pub version: String,
    /// The install script's update folder, when mounted.
    pub update_dir: std::path::PathBuf,
}

enum StreamIn {
    Bytes(Vec<u8>),
    Text(String),
}

type Streams = Arc<Mutex<HashMap<u64, mpsc::UnboundedSender<StreamIn>>>>;

fn ws_url(server: &str) -> String {
    let base = server.trim_end_matches('/');
    let base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base.to_string()
    };
    format!("{base}/api/node/connect")
}

pub async fn run(cfg: Config, provider: Arc<dyn VmProvider>) -> anyhow::Result<()> {
    let mut backoff = Duration::from_secs(1);
    loop {
        match session(&cfg, provider.clone(), &mut backoff).await {
            Ok(()) => tracing::warn!("control plane closed the connection"),
            Err(e) => tracing::warn!("connection failed: {e:#}"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

async fn session(cfg: &Config, provider: Arc<dyn VmProvider>, backoff: &mut Duration) -> anyhow::Result<()> {
    let url = ws_url(&cfg.server);
    let (ws, _) = tokio_tungstenite::connect_async(url.as_str()).await?;
    let (mut sink, mut stream) = ws.split();
    let hello = NodeToServer::Hello {
        token: cfg.token.clone(),
        name: cfg.name.clone(),
        version: cfg.version.clone(),
        provider: provider.name().into(),
        capacity: cfg.capacity,
        labels: cfg.labels.clone(),
        update: gx_proto::update::read(&cfg.update_dir),
        features: provider.features(),
    };
    sink.send(Message::text(serde_json::to_string(&hello)?)).await?;
    // Wait for Welcome.
    loop {
        match stream.next().await {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<ServerToNode>(t.as_str())? {
                ServerToNode::Welcome { node_id } => {
                    tracing::info!(%node_id, "registered with control plane at {url}");
                    // However this connection ends, come back quickly: the server restarts
                    // and runs wait for their computers.
                    *backoff = Duration::from_secs(1);
                    break;
                }
                ServerToNode::Rejected { reason } => anyhow::bail!("rejected by control plane: {reason}"),
                _ => {}
            },
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.into()),
            None => anyhow::bail!("closed during handshake"),
        }
    }

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<NodeToServer>();
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                msg = out_rx.recv() => {
                    let Some(msg) = msg else { break };
                    let Ok(text) = serde_json::to_string(&msg) else { continue };
                    if sink.send(Message::text(text)).await.is_err() { break; }
                }
                _ = ping.tick() => {
                    if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                }
            }
        }
    });

    let hb_tx = out_tx.clone();
    let hb_provider = provider.clone();
    let hb_update = cfg.update_dir.clone();
    let heartbeat = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            match hb_provider.list().await {
                Ok(vms) => {
                    let update = gx_proto::update::read(&hb_update);
                    if hb_tx.send(NodeToServer::Heartbeat { vms, update }).is_err() {
                        break;
                    }
                }
                Err(e) => tracing::warn!("cannot list computers: {e:#}"),
            }
        }
    });

    let streams: Streams = Arc::default();
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build()?;
    while let Some(msg) = stream.next().await {
        let text = match msg? {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };
        let msg: ServerToNode = match serde_json::from_str(text.as_str()) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("bad message from server: {e}");
                continue;
            }
        };
        match msg {
            ServerToNode::Request { req_id, op } => {
                let (p, tx, http) = (provider.clone(), out_tx.clone(), http.clone());
                tokio::spawn(async move {
                    let result = handle_op(&*p, &http, op).await.map_err(|e| format!("{e:#}"));
                    let _ = tx.send(NodeToServer::Reply { req_id, result });
                });
            }
            ServerToNode::StreamOpen { stream_id, vm_id, target } => {
                let (tx_in, rx_in) = mpsc::unbounded_channel();
                streams.lock().await.insert(stream_id, tx_in);
                let (p, tx, streams) = (provider.clone(), out_tx.clone(), streams.clone());
                tokio::spawn(async move {
                    let reason =
                        relay(&*p, vm_id, target, stream_id, rx_in, tx.clone()).await.err().map(|e| format!("{e:#}"));
                    streams.lock().await.remove(&stream_id);
                    let _ = tx.send(NodeToServer::StreamClosed { stream_id, reason });
                });
            }
            ServerToNode::StreamData { stream_id, data } => {
                if let Some(tx) = streams.lock().await.get(&stream_id) {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                        let _ = tx.send(StreamIn::Bytes(bytes));
                    }
                }
            }
            ServerToNode::StreamText { stream_id, text } => {
                if let Some(tx) = streams.lock().await.get(&stream_id) {
                    let _ = tx.send(StreamIn::Text(text));
                }
            }
            ServerToNode::StreamClose { stream_id } => {
                streams.lock().await.remove(&stream_id);
            }
            ServerToNode::Update => match gx_proto::update::request(&cfg.update_dir, "control plane") {
                Ok(()) => tracing::info!("update requested; the host installs it within a minute"),
                Err(e) => tracing::warn!("cannot request an update: {e}"),
            },
            ServerToNode::Welcome { .. } | ServerToNode::Rejected { .. } => {}
        }
    }
    heartbeat.abort();
    writer.abort();
    Ok(())
}

async fn handle_op(p: &dyn VmProvider, http: &reqwest::Client, op: NodeOp) -> anyhow::Result<serde_json::Value> {
    match op {
        NodeOp::CreateVm { vm_id, spec, vm_token } => {
            p.create(vm_id, &spec, &vm_token).await.map(|_| serde_json::Value::Null)
        }
        NodeOp::StartVm { vm_id } => p.start(vm_id).await.map(|_| serde_json::Value::Null),
        NodeOp::StopVm { vm_id } => p.stop(vm_id).await.map(|_| serde_json::Value::Null),
        NodeOp::DestroyVm { vm_id } => p.destroy(vm_id).await.map(|_| serde_json::Value::Null),
        NodeOp::SnapshotVm { vm_id, snapshot_id } => {
            p.snapshot(vm_id, snapshot_id).await.map(|size| serde_json::json!({ "size_bytes": size }))
        }
        NodeOp::RestoreVm { vm_id, snapshot_id } => {
            p.restore(vm_id, snapshot_id).await.map(|_| serde_json::Value::Null)
        }
        NodeOp::DeleteSnapshot { snapshot_id } => p.delete_snapshot(snapshot_id).await.map(|_| serde_json::Value::Null),
        NodeOp::VmCall { vm_id, request } => {
            let out = vm_rpc(p, http, vm_id, &request).await?;
            Ok(serde_json::to_value(out)?)
        }
    }
}

async fn vm_rpc(
    p: &dyn VmProvider,
    http: &reqwest::Client,
    vm_id: uuid::Uuid,
    req: &VmRequest,
) -> anyhow::Result<VmOutput> {
    let ep = p.endpoint(vm_id).await?;
    let resp = http
        .post(format!("{}/rpc", ep.base))
        .header(gx_proto::VM_TOKEN_HEADER, &ep.token)
        .timeout(Duration::from_secs(660))
        .json(req)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("computer {vm_id} unreachable: {e}"))?;
    if !resp.status().is_success() {
        anyhow::bail!("the computer's daemon returned HTTP {}", resp.status());
    }
    Ok(resp.json().await?)
}

async fn relay(
    p: &dyn VmProvider,
    vm_id: uuid::Uuid,
    target: StreamTarget,
    stream_id: u64,
    mut rx_in: mpsc::UnboundedReceiver<StreamIn>,
    tx: mpsc::UnboundedSender<NodeToServer>,
) -> anyhow::Result<()> {
    let ep = p.endpoint(vm_id).await?;
    let ws_base = ep.base.replacen("http://", "ws://", 1);
    let url = match target {
        StreamTarget::Pty { cols, rows } => format!("{ws_base}/pty?cols={cols}&rows={rows}&token={}", ep.token),
        StreamTarget::Vnc => format!("{ws_base}/vnc?token={}", ep.token),
    };
    let (ws, _) = tokio_tungstenite::connect_async(url.as_str()).await?;
    let (mut sink, mut stream) = ws.split();
    let b64 = base64::engine::general_purpose::STANDARD;
    loop {
        tokio::select! {
            input = rx_in.recv() => match input {
                Some(StreamIn::Bytes(b)) => sink.send(Message::Binary(b.into())).await?,
                Some(StreamIn::Text(t)) => sink.send(Message::text(t)).await?,
                None => break,
            },
            out = stream.next() => match out {
                Some(Ok(Message::Binary(b))) => { let _ = tx.send(NodeToServer::StreamData { stream_id, data: b64.encode(&b) }); }
                Some(Ok(Message::Text(t))) => { let _ = tx.send(NodeToServer::StreamData { stream_id, data: b64.encode(t.as_bytes()) }); }
                Some(Ok(Message::Close(_))) | None => break,
                Some(Err(e)) => return Err(e.into()),
                _ => {}
            }
        }
    }
    let _ = sink.send(Message::Close(None)).await;
    Ok(())
}
