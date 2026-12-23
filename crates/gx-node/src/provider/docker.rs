//! Computers through the `docker` (or `podman`) CLI.
//! Each computer is a container named `gx-vm-<id>` on a user bridge network; gx-vm inside
//! listens on port 7070 and is reached at the container's IP.
//!
//! A whole-node computer is such a container too, but privileged and in the host's PID
//! namespace: gx-vm binds its port in the container's network, then joins the host's
//! other namespaces (`gx-vm --enter-host`), so what it runs runs on the host.
//!
//! Images labelled `io.genesis-x.systemd=1` (ours) boot systemd as PID 1. They get
//! CAP_SYS_ADMIN to make their cgroup namespace writable, and their init drops it again
//! before systemd starts; other images never get it.
use super::*;
use gx_proto::node::VmState;

pub struct Docker {
    bin: String,
    network: String,
    default_image: String,
    state: StateFile,
}

impl Docker {
    pub async fn new(
        bin: String,
        network: String,
        default_image: String,
        data_dir: &std::path::Path,
    ) -> anyhow::Result<Self> {
        let d = Self { bin, network, default_image, state: StateFile::load(data_dir)? };
        d.cli(&["version", "--format", "{{.Server.Version}}"])
            .await
            .map_err(|e| anyhow::anyhow!("{} is not usable: {e}", d.bin))?;
        if d.cli(&["network", "inspect", &d.network]).await.is_err() {
            d.cli(&["network", "create", &d.network]).await?;
        }
        Ok(d)
    }

    async fn cli(&self, args: &[&str]) -> anyhow::Result<String> {
        let out = tokio::process::Command::new(&self.bin).args(args).output().await?;
        if !out.status.success() {
            anyhow::bail!(
                "{} {}: {}",
                self.bin,
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Whether `image` boots systemd and so needs CAP_SYS_ADMIN at start. Pulls it first
    /// when it is not here yet, since `docker run` would pull it anyway.
    async fn boots_systemd(&self, image: &str) -> bool {
        let label = ["image", "inspect", "-f", "{{index .Config.Labels \"io.genesis-x.systemd\"}}", image];
        let mut found = self.cli(&label).await;
        if found.is_err() && self.cli(&["pull", "-q", image]).await.is_ok() {
            found = self.cli(&label).await;
        }
        found.is_ok_and(|v| v == "1")
    }

    /// Whether this provider made the computer.
    pub async fn has(&self, id: Uuid) -> bool {
        self.state.vms.lock().await.contains_key(&id)
    }

    fn name_of(id: Uuid) -> String {
        format!("gx-vm-{id}")
    }

    /// Snapshots are images; a computer restored from one runs its own tag of it, so
    /// the snapshot can be deleted while the computer keeps running.
    fn snapshot_tag(id: Uuid) -> String {
        format!("gx-snapshot:{id}")
    }

    fn restored_tag(vm_id: Uuid) -> String {
        format!("gx-restored:{vm_id}")
    }

    async fn create_host(
        &self,
        vm_id: Uuid,
        spec: &VmSpec,
        token: &str,
        name: &str,
        image: String,
    ) -> anyhow::Result<()> {
        let label = format!("gx.vm={vm_id}");
        let token_env = format!("GX_VM_TOKEN={token}");
        let mut args: Vec<String> = [
            "run",
            "-d",
            "--name",
            name,
            "--label",
            &label,
            "--label",
            "gx.host=1",
            "--network",
            &self.network,
            "--privileged",
            "--pid",
            "host",
            "--user",
            "0:0",
            "--restart",
            "unless-stopped",
            "-e",
            "HOME=/root",
            "-e",
            &token_env,
            "--entrypoint",
            "/usr/local/bin/gx-vm",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for (k, v) in &spec.env {
            args.push("-e".into());
            args.push(format!("{k}={v}"));
        }
        args.push(image);
        args.push("--enter-host".into());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.cli(&refs).await?;
        // An image too old for --enter-host exits at once; say so instead of reporting a dead computer later.
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let state = self.cli(&["inspect", "-f", "{{.State.Status}}", name]).await.unwrap_or_default();
        if state != "running" {
            let logs = tokio::process::Command::new(&self.bin).args(["logs", "--tail", "5", name]).output().await;
            let logs = logs
                .map(|o| format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
                .unwrap_or_default();
            let logs = logs.trim();
            let _ = self.cli(&["rm", "-f", name]).await;
            anyhow::bail!("the host computer did not start ({state}): {logs}");
        }
        let mut vms = self.state.vms.lock().await;
        vms.insert(vm_id, VmRecord { token: token.into(), spec: spec.clone(), port: None, stopped: false });
        self.state.save(&vms).await
    }
}

#[async_trait]
impl VmProvider for Docker {
    fn name(&self) -> &'static str {
        "docker"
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
        let tag = Self::snapshot_tag(snapshot_id);
        self.cli(&["commit", "--pause=true", "-m", "Genesis X snapshot", &Self::name_of(vm_id), &tag]).await?;
        let size = self.cli(&["image", "inspect", "-f", "{{.Size}}", &tag]).await?;
        Ok(size.parse().unwrap_or(0))
    }

    async fn restore(&self, vm_id: Uuid, snapshot_id: Uuid) -> anyhow::Result<()> {
        let rec = snapshot_target(self.state.vms.lock().await.get(&vm_id), vm_id)?;
        let restored = Self::restored_tag(vm_id);
        self.cli(&["tag", &Self::snapshot_tag(snapshot_id), &restored]).await?;
        self.cli(&["rm", "-f", &Self::name_of(vm_id)]).await?;
        let spec = VmSpec { image: Some(restored), ..rec.spec };
        self.create(vm_id, &spec, &rec.token).await
    }

    async fn delete_snapshot(&self, snapshot_id: Uuid) -> anyhow::Result<()> {
        match self.cli(&["rmi", &Self::snapshot_tag(snapshot_id)]).await {
            Err(e) if e.to_string().contains("No such image") => Ok(()),
            r => r.map(|_| ()),
        }
    }

    async fn create(&self, vm_id: Uuid, spec: &VmSpec, token: &str) -> anyhow::Result<()> {
        let image = spec.image.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| self.default_image.clone());
        let name = Self::name_of(vm_id);
        if spec.host {
            return self.create_host(vm_id, spec, token, &name, image).await;
        }
        let cpus = format!("{}", spec.cpus.max(0.1));
        let mem = format!("{}m", spec.memory_mb.max(128));
        let label = format!("gx.vm={vm_id}");
        let token_env = format!("GX_VM_TOKEN={token}");
        let mut args: Vec<String> = [
            "run",
            "-d",
            "--name",
            &name,
            "--hostname",
            &name[..name.len().min(20)],
            "--label",
            &label,
            "--network",
            &self.network,
            "--cpus",
            &cpus,
            "--memory",
            &mem,
            "--shm-size",
            "1g",
            "--restart",
            "unless-stopped",
            "-e",
            &token_env,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        for (k, v) in &spec.env {
            args.push("-e".into());
            args.push(format!("{k}={v}"));
        }
        if self.boots_systemd(&image).await {
            args.extend(["--cap-add".into(), "SYS_ADMIN".into()]);
        }
        args.push(image);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.cli(&refs).await?;
        let mut vms = self.state.vms.lock().await;
        vms.insert(vm_id, VmRecord { token: token.into(), spec: spec.clone(), port: None, stopped: false });
        self.state.save(&vms).await
    }

    async fn start(&self, vm_id: Uuid) -> anyhow::Result<()> {
        self.cli(&["start", &Self::name_of(vm_id)]).await.map(|_| ())
    }

    async fn stop(&self, vm_id: Uuid) -> anyhow::Result<()> {
        self.cli(&["stop", "-t", "10", &Self::name_of(vm_id)]).await.map(|_| ())
    }

    async fn destroy(&self, vm_id: Uuid) -> anyhow::Result<()> {
        let _ = self.cli(&["rm", "-f", &Self::name_of(vm_id)]).await;
        let _ = self.cli(&["rmi", &Self::restored_tag(vm_id)]).await;
        let mut vms = self.state.vms.lock().await;
        vms.remove(&vm_id);
        self.state.save(&vms).await
    }

    async fn endpoint(&self, vm_id: Uuid) -> anyhow::Result<Endpoint> {
        let token = self
            .state
            .vms
            .lock()
            .await
            .get(&vm_id)
            .map(|r| r.token.clone())
            .ok_or_else(|| anyhow::anyhow!("unknown computer {vm_id} on this node"))?;
        let fmt = format!("{{{{(index .NetworkSettings.Networks \"{}\").IPAddress}}}}", self.network);
        let ip = self.cli(&["inspect", "-f", &fmt, &Self::name_of(vm_id)]).await?;
        if ip.is_empty() {
            anyhow::bail!("computer {vm_id} has no IP (is it running?)");
        }
        Ok(Endpoint { base: format!("http://{ip}:{}", gx_proto::VM_PORT), token })
    }

    async fn list(&self) -> anyhow::Result<Vec<VmReport>> {
        let out =
            self.cli(&["ps", "-a", "--filter", "label=gx.vm", "--format", "{{.Label \"gx.vm\"}} {{.State}}"]).await?;
        let mut seen = std::collections::HashSet::new();
        let mut reports: Vec<VmReport> = out
            .lines()
            .filter_map(|l| {
                let (id, st) = l.split_once(' ')?;
                let vm_id: Uuid = id.parse().ok()?;
                seen.insert(vm_id);
                let state = match st {
                    "running" => VmState::Running,
                    "created" | "restarting" => VmState::Creating,
                    "exited" | "paused" => VmState::Stopped,
                    _ => VmState::Error,
                };
                Some(VmReport { vm_id, state })
            })
            .collect();
        for id in self.state.vms.lock().await.keys() {
            if !seen.contains(id) {
                reports.push(VmReport { vm_id: *id, state: VmState::Missing });
            }
        }
        Ok(reports)
    }
}
