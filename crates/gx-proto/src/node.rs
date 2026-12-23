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

/// A node feature (reported in `Hello::features`): it can run a computer that is the
/// whole node (`VmSpec::host`).
pub const FEATURE_HOST_COMPUTER: &str = "host_computer";

/// A node feature: it can snapshot a computer's disk and restore it (not whole-node
/// computers).
pub const FEATURE_SNAPSHOTS: &str = "snapshots";

/// A node feature: it relays the browser actions the vault uses (filling a secret into
/// a page, answering passkey requests). Older nodes drop requests they cannot parse.
pub const FEATURE_BROWSER_VAULT: &str = "browser_vault";

/// A node feature: it relays browser actions in a page's frames (`frame`), and the
/// vault's typing into desktop apps (`DesktopAction::Fill`).
pub const FEATURE_FRAMES_DESKTOP_FILL: &str = "frames_desktop_fill";

/// A node feature: it relays the browser and desktop actions added with page snapshots
/// (`BrowserAction::is_gui_tools`, `DesktopAction::is_gui_tools`).
pub const FEATURE_GUI_TOOLS: &str = "gui_tools";

/// What the control plane asks a node to build. The protocol keeps the name VM; the
/// panel calls these computers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmSpec {
    #[serde(default)]
    pub image: Option<String>,
    pub cpus: f32,
    pub memory_mb: u64,
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// The whole node is the computer: gx-vm runs as root in the host's namespaces, with
    /// no isolation and no resource limits. `cpus` and `memory_mb` are ignored.
    #[serde(default)]
    pub host: bool,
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
    CreateVm {
        vm_id: Uuid,
        spec: VmSpec,
        vm_token: String,
    },
    StartVm {
        vm_id: Uuid,
    },
    StopVm {
        vm_id: Uuid,
    },
    DestroyVm {
        vm_id: Uuid,
    },
    VmCall {
        vm_id: Uuid,
        request: VmRequest,
    },
    /// Save the computer's disk; replies `{"size_bytes": n}`.
    SnapshotVm {
        vm_id: Uuid,
        snapshot_id: Uuid,
    },
    /// Replace the computer's disk with a snapshot of it and start it again.
    RestoreVm {
        vm_id: Uuid,
        snapshot_id: Uuid,
    },
    DeleteSnapshot {
        snapshot_id: Uuid,
    },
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
        /// What this node can do beyond running containers, e.g. `FEATURE_HOST_COMPUTER`.
        #[serde(default)]
        features: Vec<String>,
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
