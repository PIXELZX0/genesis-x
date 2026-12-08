use crate::vm::VmRequest;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Capacity {
    pub cpus: f32,
    pub memory_mb: u64,
    pub vms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmSpec {
    #[serde(default)]
    pub image: Option<String>,
    pub cpus: f32,
    pub memory_mb: u64,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VmState {
    Creating,
    Running,
    Stopped,
    Error,
    Missing,
}

impl VmState {
    pub fn as_str(&self) -> &'static str {
        match self {
            VmState::Creating => "creating",
            VmState::Running => "running",
            VmState::Stopped => "stopped",
            VmState::Error => "error",
            VmState::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmReport {
    pub vm_id: Uuid,
    pub state: VmState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeOp {
    CreateVm { vm_id: Uuid, spec: VmSpec, vm_token: String },
    StartVm { vm_id: Uuid },
    StopVm { vm_id: Uuid },
    DestroyVm { vm_id: Uuid },
    VmCall { vm_id: Uuid, request: VmRequest },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StreamTarget {
    Pty { cols: u16, rows: u16 },
    Vnc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeToServer {
    Hello {
        token: String,
        name: String,
        version: String,
        provider: String,
        capacity: Capacity,
        #[serde(default)]
        labels: HashMap<String, String>,
        /// Present when the node was installed by the install script, which can update it.
        #[serde(default)]
        update: Option<crate::update::UpdateInfo>,
    },
    Heartbeat {
        vms: Vec<VmReport>,
        #[serde(default)]
        update: Option<crate::update::UpdateInfo>,
    },
    Reply {
        req_id: u64,
        result: Result<serde_json::Value, String>,
    },
    StreamData {
        stream_id: u64,
        /// base64
        data: String,
    },
    StreamClosed {
        stream_id: u64,
        #[serde(default)]
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerToNode {
    Welcome {
        node_id: Uuid,
    },
    Rejected {
        reason: String,
    },
    Request {
        req_id: u64,
        op: NodeOp,
    },
    StreamOpen {
        stream_id: u64,
        vm_id: Uuid,
        target: StreamTarget,
    },
    /// base64 for binary data; `text` frames (control messages) use `StreamText`.
    StreamData {
        stream_id: u64,
        data: String,
    },
    StreamText {
        stream_id: u64,
        text: String,
    },
    StreamClose {
        stream_id: u64,
    },
    /// Install the newest release on the node's channel (only sent to nodes that
    /// reported `update` info).
    Update,
}
