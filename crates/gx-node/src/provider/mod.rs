//! Computer backends. A provider turns `VmSpec`s into running machines that run gx-vm:
//! containers, QEMU virtual machines, or the whole node when `VmSpec::host` is set.
pub mod docker;
pub mod local;
pub mod qemu;

use async_trait::async_trait;
use gx_proto::node::{Capacity, VmReport, VmSpec};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf};
use tokio::sync::Mutex;
use uuid::Uuid;

/// How the node reaches gx-vm inside a VM.
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// e.g. `http://172.18.0.5:7070`
    pub base: String,
    pub token: String,
}

#[async_trait]
pub trait VmProvider: Send + Sync {
    fn name(&self) -> &'static str;
    /// Features reported to the control plane (`gx_proto::node::FEATURE_*`).
    fn features(&self) -> Vec<String> {
        Vec::new()
    }
    async fn create(&self, vm_id: Uuid, spec: &VmSpec, token: &str) -> anyhow::Result<()>;
    async fn start(&self, vm_id: Uuid) -> anyhow::Result<()>;
    async fn stop(&self, vm_id: Uuid) -> anyhow::Result<()>;
    async fn destroy(&self, vm_id: Uuid) -> anyhow::Result<()>;
    async fn endpoint(&self, vm_id: Uuid) -> anyhow::Result<Endpoint>;
    async fn list(&self) -> anyhow::Result<Vec<VmReport>>;
    /// Save the computer's disk as snapshot `snapshot_id`; returns its size in bytes.
    async fn snapshot(&self, _vm_id: Uuid, _snapshot_id: Uuid) -> anyhow::Result<u64> {
        anyhow::bail!("this node cannot take snapshots")
    }
    /// Replace the computer's disk with a snapshot and start the computer.
    async fn restore(&self, _vm_id: Uuid, _snapshot_id: Uuid) -> anyhow::Result<()> {
        anyhow::bail!("this node cannot restore snapshots")
    }
    async fn delete_snapshot(&self, _snapshot_id: Uuid) -> anyhow::Result<()> {
        Ok(())
    }
    /// Called once at startup to bring back VMs that should be running.
    async fn recover(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Per-VM data the node keeps on disk (tokens are needed to reach VMs after restarts).
/// The node's own copy of a computer: refuse snapshots of whole-node computers.
pub(crate) fn snapshot_target(rec: Option<&VmRecord>, vm_id: Uuid) -> anyhow::Result<VmRecord> {
    let rec = rec.cloned().ok_or_else(|| anyhow::anyhow!("unknown computer {vm_id} on this node"))?;
    if rec.spec.host {
        anyhow::bail!("a whole-node computer cannot be snapshotted");
    }
    Ok(rec)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmRecord {
    pub token: String,
    pub spec: VmSpec,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub stopped: bool,
}

pub struct StateFile {
    path: PathBuf,
    pub vms: Mutex<HashMap<Uuid, VmRecord>>,
}

impl StateFile {
    pub fn load(dir: &std::path::Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("vms.json");
        let vms = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path, vms: Mutex::new(vms) })
    }

    pub async fn save(&self, vms: &HashMap<Uuid, VmRecord>) -> anyhow::Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(vms)?).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await?;
        }
        tokio::fs::rename(&tmp, &self.path).await?;
        Ok(())
    }
}

pub fn host_capacity() -> Capacity {
    let cpus = std::thread::available_parallelism().map(|n| n.get() as f32).unwrap_or(1.0);
    let memory_mb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|kb| kb.parse::<u64>().ok())
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0);
    Capacity { cpus, memory_mb, vms: 0 }
}
