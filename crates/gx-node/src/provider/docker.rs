//! Container-backed VMs through the `docker` (or `podman`) CLI.
//! Each VM is a container named `gx-vm-<id>` on a user bridge network; gx-guest inside
//! listens on port 7070 and is reached at the container's IP.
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

    fn name_of(id: Uuid) -> String {
        format!("gx-vm-{id}")
    }
}

#[async_trait]
impl VmProvider for Docker {
    fn name(&self) -> &'static str {
        "docker"
    }

    async fn create(&self, vm_id: Uuid, spec: &VmSpec, token: &str) -> anyhow::Result<()> {
        let image = spec.image.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| self.default_image.clone());
        let name = Self::name_of(vm_id);
        let cpus = format!("{}", spec.cpus.max(0.1));
        let mem = format!("{}m", spec.memory_mb.max(128));
        let label = format!("gx.vm={vm_id}");
        let token_env = format!("GX_GUEST_TOKEN={token}");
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
            .ok_or_else(|| anyhow::anyhow!("unknown VM {vm_id} on this node"))?;
        let fmt = format!("{{{{(index .NetworkSettings.Networks \"{}\").IPAddress}}}}", self.network);
        let ip = self.cli(&["inspect", "-f", &fmt, &Self::name_of(vm_id)]).await?;
        if ip.is_empty() {
            anyhow::bail!("VM {vm_id} has no IP (is it running?)");
        }
        Ok(Endpoint { base: format!("http://{ip}:{}", gx_proto::GUEST_PORT), token })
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
