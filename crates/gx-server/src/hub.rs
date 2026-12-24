//! Live connections to nodes. Requests are multiplexed over each node's WebSocket and
//! matched to replies by id; byte streams (terminal, VNC) are routed by stream id.
use gx_proto::{
    node::{NodeOp, ServerToNode, StreamTarget},
    vm::{VmOutput, VmRequest},
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

pub enum StreamOut {
    Data(Vec<u8>),
    Closed(Option<String>),
}

struct Conn {
    conn_id: u64,
    tx: mpsc::UnboundedSender<ServerToNode>,
}

#[derive(Default)]
struct Inner {
    nodes: HashMap<Uuid, Conn>,
    pending: HashMap<u64, (Uuid, oneshot::Sender<Result<serde_json::Value, String>>)>,
    streams: HashMap<u64, (Uuid, mpsc::UnboundedSender<StreamOut>)>,
}

#[derive(Default)]
pub struct NodeHub {
    inner: Mutex<Inner>,
    next: AtomicU64,
    /// Until then a node that is not connected may still be on its way back.
    returning: std::sync::OnceLock<tokio::time::Instant>,
}

#[derive(Debug, thiserror::Error)]
pub enum HubError {
    #[error("node is offline")]
    Offline,
    #[error("node did not answer in time")]
    Timeout,
    #[error("{0}")]
    Remote(String),
}

impl NodeHub {
    fn id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The server just started: nodes it had before are reconnecting, so requests wait
    /// for theirs this long instead of failing.
    pub fn expect_nodes(&self, within: Duration) {
        let _ = self.returning.set(tokio::time::Instant::now() + within);
    }

    async fn wait_for(&self, node: Uuid) {
        while !self.is_online(node) && self.returning.get().is_some_and(|t| tokio::time::Instant::now() < *t) {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Register a node connection; returns its connection id (for unregister).
    pub fn register(&self, node: Uuid, tx: mpsc::UnboundedSender<ServerToNode>) -> u64 {
        let conn_id = self.id();
        let mut g = self.inner.lock().expect("hub lock");
        g.nodes.insert(node, Conn { conn_id, tx });
        conn_id
    }

    pub fn unregister(&self, node: Uuid, conn_id: u64) {
        let mut g = self.inner.lock().expect("hub lock");
        if g.nodes.get(&node).is_some_and(|c| c.conn_id == conn_id) {
            g.nodes.remove(&node);
            let dead: Vec<u64> = g.pending.iter().filter(|(_, (n, _))| *n == node).map(|(k, _)| *k).collect();
            for k in dead {
                if let Some((_, tx)) = g.pending.remove(&k) {
                    let _ = tx.send(Err("node disconnected".into()));
                }
            }
            let dead: Vec<u64> = g.streams.iter().filter(|(_, (n, _))| *n == node).map(|(k, _)| *k).collect();
            for k in dead {
                if let Some((_, tx)) = g.streams.remove(&k) {
                    let _ = tx.send(StreamOut::Closed(Some("node disconnected".into())));
                }
            }
        }
    }

    pub fn is_online(&self, node: Uuid) -> bool {
        self.inner.lock().expect("hub lock").nodes.contains_key(&node)
    }

    pub fn online(&self) -> Vec<Uuid> {
        self.inner.lock().expect("hub lock").nodes.keys().copied().collect()
    }

    pub fn resolve(&self, req_id: u64, result: Result<serde_json::Value, String>) {
        if let Some((_, tx)) = self.inner.lock().expect("hub lock").pending.remove(&req_id) {
            let _ = tx.send(result);
        }
    }

    pub fn stream_data(&self, stream_id: u64, data: Vec<u8>) {
        if let Some((_, tx)) = self.inner.lock().expect("hub lock").streams.get(&stream_id) {
            let _ = tx.send(StreamOut::Data(data));
        }
    }

    pub fn stream_closed(&self, stream_id: u64, reason: Option<String>) {
        if let Some((_, tx)) = self.inner.lock().expect("hub lock").streams.remove(&stream_id) {
            let _ = tx.send(StreamOut::Closed(reason));
        }
    }

    pub fn send(&self, node: Uuid, msg: ServerToNode) -> Result<(), HubError> {
        let g = self.inner.lock().expect("hub lock");
        let c = g.nodes.get(&node).ok_or(HubError::Offline)?;
        c.tx.send(msg).map_err(|_| HubError::Offline)
    }

    pub async fn request(&self, node: Uuid, op: NodeOp, timeout: Duration) -> Result<serde_json::Value, HubError> {
        self.wait_for(node).await;
        let req_id = self.id();
        let (tx, rx) = oneshot::channel();
        self.inner.lock().expect("hub lock").pending.insert(req_id, (node, tx));
        if let Err(e) = self.send(node, ServerToNode::Request { req_id, op }) {
            self.inner.lock().expect("hub lock").pending.remove(&req_id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(HubError::Remote(e)),
            Ok(Err(_)) => Err(HubError::Offline),
            Err(_) => {
                self.inner.lock().expect("hub lock").pending.remove(&req_id);
                Err(HubError::Timeout)
            }
        }
    }

    pub async fn vm_call(
        &self,
        node: Uuid,
        vm_id: Uuid,
        request: VmRequest,
        timeout: Duration,
    ) -> Result<VmOutput, HubError> {
        let v = self.request(node, NodeOp::VmCall { vm_id, request }, timeout).await?;
        serde_json::from_value(v).map_err(|e| HubError::Remote(format!("bad reply from the computer: {e}")))
    }

    pub fn open_stream(
        &self,
        node: Uuid,
        vm_id: Uuid,
        target: StreamTarget,
    ) -> Result<(u64, mpsc::UnboundedReceiver<StreamOut>), HubError> {
        let stream_id = self.id();
        let (tx, rx) = mpsc::unbounded_channel();
        self.inner.lock().expect("hub lock").streams.insert(stream_id, (node, tx));
        if let Err(e) = self.send(node, ServerToNode::StreamOpen { stream_id, vm_id, target }) {
            self.inner.lock().expect("hub lock").streams.remove(&stream_id);
            return Err(e);
        }
        Ok((stream_id, rx))
    }

    pub fn stream_send(&self, node: Uuid, stream_id: u64, data: &[u8]) {
        use base64::Engine;
        let _ = self.send(
            node,
            ServerToNode::StreamData { stream_id, data: base64::engine::general_purpose::STANDARD.encode(data) },
        );
    }

    pub fn stream_text(&self, node: Uuid, stream_id: u64, text: String) {
        let _ = self.send(node, ServerToNode::StreamText { stream_id, text });
    }

    pub fn close_stream(&self, node: Uuid, stream_id: u64) {
        self.inner.lock().expect("hub lock").streams.remove(&stream_id);
        let _ = self.send(node, ServerToNode::StreamClose { stream_id });
    }
}
