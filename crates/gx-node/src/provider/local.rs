//! DEVELOPMENT ONLY: computers are gx-vm processes on the node host, each with its own
//! home directory. There is no isolation at all; use the docker provider in production.
//! A whole-node computer is one such process working in the node user's real home.
use super::*;
use gx_proto::node::VmState;
use tokio::process::Child;

pub struct Local {
    vm_bin: PathBuf,
    root: PathBuf,
    snapshots: PathBuf,
    state: StateFile,
    procs: Mutex<HashMap<Uuid, Child>>,
}

impl Local {
    pub fn new(vm_bin: PathBuf, data_dir: &std::path::Path) -> anyhow::Result<Self> {
        tracing::warn!("local provider: computers are plain processes without isolation (development only)");
        Ok(Self {
            vm_bin,
            root: data_dir.join("vms"),
            snapshots: data_dir.join("snapshots"),
            state: StateFile::load(data_dir)?,
            procs: Mutex::new(HashMap::new()),
        })
    }

    fn free_port() -> anyhow::Result<u16> {
        Ok(std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
    }

    async fn spawn(&self, vm_id: Uuid, rec: &VmRecord) -> anyhow::Result<()> {
        let port = rec.port.ok_or_else(|| anyhow::anyhow!("no port"))?;
        let home = if rec.spec.host {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
        } else {
            let home = self.root.join(vm_id.to_string());
            tokio::fs::create_dir_all(&home).await?;
            home
        };
        let child = tokio::process::Command::new(&self.vm_bin)
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--root")
            .arg(&home)
            .env("GX_VM_TOKEN", &rec.token)
            .env("HOME", &home)
            .envs(&rec.spec.env)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| anyhow::anyhow!("cannot start {}: {e}", self.vm_bin.display()))?;
        self.procs.lock().await.insert(vm_id, child);
        // Wait until the VM daemon answers.
        let url = format!("http://127.0.0.1:{port}/healthz");
        for _ in 0..50 {
            if reqwest::get(&url).await.is_ok_and(|r| r.status().is_success()) {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        anyhow::bail!("the daemon of computer {vm_id} did not become healthy")
    }
}

#[async_trait]
impl VmProvider for Local {
    fn name(&self) -> &'static str {
        "local"
    }

    fn features(&self) -> Vec<String> {
        vec![
            gx_proto::node::FEATURE_HOST_COMPUTER.into(),
            gx_proto::node::FEATURE_SNAPSHOTS.into(),
            gx_proto::node::FEATURE_BROWSER_VAULT.into(),
            gx_proto::node::FEATURE_FRAMES_DESKTOP_FILL.into(),
            gx_proto::node::FEATURE_GUI_TOOLS.into(),
        ]
    }

    async fn snapshot(&self, vm_id: Uuid, snapshot_id: Uuid) -> anyhow::Result<u64> {
        snapshot_target(self.state.vms.lock().await.get(&vm_id), vm_id)?;
        tokio::fs::create_dir_all(&self.snapshots).await?;
        let to = self.snapshots.join(snapshot_id.to_string());
        copy_dir(&self.root.join(vm_id.to_string()), &to).await?;
        dir_size(&to).await
    }

    async fn restore(&self, vm_id: Uuid, snapshot_id: Uuid) -> anyhow::Result<()> {
        snapshot_target(self.state.vms.lock().await.get(&vm_id), vm_id)?;
        let from = self.snapshots.join(snapshot_id.to_string());
        if !tokio::fs::try_exists(&from).await? {
            anyhow::bail!("snapshot {snapshot_id} is not on this node");
        }
        self.stop(vm_id).await?;
        let home = self.root.join(vm_id.to_string());
        let _ = tokio::fs::remove_dir_all(&home).await;
        copy_dir(&from, &home).await?;
        self.start(vm_id).await
    }

    async fn delete_snapshot(&self, snapshot_id: Uuid) -> anyhow::Result<()> {
        match tokio::fs::remove_dir_all(self.snapshots.join(snapshot_id.to_string())).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    async fn create(&self, vm_id: Uuid, spec: &VmSpec, token: &str) -> anyhow::Result<()> {
        let rec = VmRecord { token: token.into(), spec: spec.clone(), port: Some(Self::free_port()?), stopped: false };
        self.spawn(vm_id, &rec).await?;
        let mut vms = self.state.vms.lock().await;
        vms.insert(vm_id, rec);
        self.state.save(&vms).await
    }

    async fn start(&self, vm_id: Uuid) -> anyhow::Result<()> {
        let mut rec =
            self.state.vms.lock().await.get(&vm_id).cloned().ok_or_else(|| anyhow::anyhow!("unknown computer"))?;
        if let Some(c) = self.procs.lock().await.get_mut(&vm_id) {
            if c.try_wait()?.is_none() {
                return Ok(());
            }
        }
        rec.port = Some(Self::free_port()?);
        rec.stopped = false;
        self.spawn(vm_id, &rec).await?;
        let mut vms = self.state.vms.lock().await;
        vms.insert(vm_id, rec);
        self.state.save(&vms).await
    }

    async fn stop(&self, vm_id: Uuid) -> anyhow::Result<()> {
        if let Some(mut c) = self.procs.lock().await.remove(&vm_id) {
            let _ = c.kill().await;
        }
        let mut vms = self.state.vms.lock().await;
        if let Some(r) = vms.get_mut(&vm_id) {
            r.stopped = true;
        }
        self.state.save(&vms).await
    }

    async fn destroy(&self, vm_id: Uuid) -> anyhow::Result<()> {
        if let Some(mut c) = self.procs.lock().await.remove(&vm_id) {
            let _ = c.kill().await;
        }
        let mut vms = self.state.vms.lock().await;
        // A whole-node computer works in the real home directory: leave it alone.
        if !vms.get(&vm_id).is_some_and(|r| r.spec.host) {
            let _ = tokio::fs::remove_dir_all(self.root.join(vm_id.to_string())).await;
        }
        vms.remove(&vm_id);
        self.state.save(&vms).await
    }

    async fn endpoint(&self, vm_id: Uuid) -> anyhow::Result<Endpoint> {
        let vms = self.state.vms.lock().await;
        let r = vms.get(&vm_id).ok_or_else(|| anyhow::anyhow!("unknown computer {vm_id} on this node"))?;
        if r.stopped {
            anyhow::bail!("the computer is stopped");
        }
        Ok(Endpoint { base: format!("http://127.0.0.1:{}", r.port.unwrap_or(0)), token: r.token.clone() })
    }

    async fn list(&self) -> anyhow::Result<Vec<VmReport>> {
        let vms = self.state.vms.lock().await.clone();
        let mut procs = self.procs.lock().await;
        Ok(vms
            .into_iter()
            .map(|(id, r)| {
                let alive = procs.get_mut(&id).is_some_and(|c| matches!(c.try_wait(), Ok(None)));
                let state = if r.stopped {
                    VmState::Stopped
                } else if alive {
                    VmState::Running
                } else {
                    VmState::Error
                };
                VmReport { vm_id: id, state }
            })
            .collect())
    }

    async fn recover(&self) -> anyhow::Result<()> {
        let vms = self.state.vms.lock().await.clone();
        for (id, rec) in vms {
            if !rec.stopped {
                if let Err(e) = self.start(id).await {
                    tracing::warn!(%id, "could not restart computer: {e:#}");
                }
            }
        }
        Ok(())
    }
}

async fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> anyhow::Result<()> {
    let out = tokio::process::Command::new("cp").arg("-a").arg(from).arg(to).output().await?;
    if !out.status.success() {
        anyhow::bail!("copying {}: {}", from.display(), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

async fn dir_size(dir: &std::path::Path) -> anyhow::Result<u64> {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let mut rd = tokio::fs::read_dir(&d).await?;
        while let Some(e) = rd.next_entry().await? {
            let m = e.metadata().await?;
            if m.is_dir() {
                stack.push(e.path());
            } else {
                total += m.len();
            }
        }
    }
    Ok(total)
}
