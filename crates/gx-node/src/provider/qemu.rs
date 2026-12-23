//! Computers as QEMU virtual machines, each with its own kernel.
//!
//! Disks come from the VM images' QEMU variants: for a container image `repo:tag` the
//! node pulls `repo:qemu-tag` with the docker CLI (unless that image is on the host), an image holding only `/gx/disk.qcow2`
//! (an ext4 root filesystem), `/gx/vmlinuz` and `/gx/initrd.img`. It copies them into
//! `<data>/qemu/images/` once and removes the image again; every computer then gets a
//! copy-on-write overlay of that disk, grown to `--qemu-disk-gb` (the guest grows its
//! filesystem at boot).
//!
//! QEMU boots the kernel directly (no bootloader or firmware), with user-mode
//! networking: gx-vm's port 7070 in the guest is forwarded to a free port on 127.0.0.1,
//! which is where the node reaches it. The guest reads its settings (GX_VM_TOKEN and the
//! spec's environment) from fw_cfg entry `opt/gx/env`. KVM is used when /dev/kvm can be
//! opened; otherwise QEMU emulates the CPU (TCG), which is much slower.
//!
//! Each QEMU runs daemonized with a pid file and a QMP socket in the computer's folder,
//! so the node can restart without stopping the computers (in a container, give it an
//! init such as `docker run --init`, which reaps them). Snapshots pause the guest through
//! QMP and copy its disk, flattened, to `<data>/qemu/snapshots/<id>.qcow2`.
//!
//! A whole-node computer has nothing to do with QEMU: it goes to the docker provider
//! when this node also has Docker, as installed nodes do.
use super::*;
use gx_proto::node::VmState;
use std::path::Path;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub struct QemuConfig {
    /// qemu-system-<arch>; empty picks the one for this machine.
    pub qemu_bin: String,
    pub img_bin: String,
    /// The docker (or podman) CLI that pulls disk images.
    pub docker_bin: String,
    /// Default computer image, as a container image reference.
    pub default_image: String,
    /// Size of each computer's disk.
    pub disk_gb: u32,
}

pub struct Qemu {
    cfg: QemuConfig,
    arch: Arch,
    kvm: bool,
    root: PathBuf,
    state: StateFile,
    /// Whole-node computers.
    host: Option<docker::Docker>,
    /// One disk image download at a time.
    pulling: Mutex<()>,
}

#[derive(Clone, Copy)]
enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    fn here() -> anyhow::Result<Self> {
        match std::env::consts::ARCH {
            "x86_64" => Ok(Self::X86_64),
            "aarch64" => Ok(Self::Aarch64),
            a => anyhow::bail!("the qemu provider runs on x86_64 and aarch64 hosts, not {a}"),
        }
    }

    fn qemu(self) -> &'static str {
        match self {
            Self::X86_64 => "qemu-system-x86_64",
            Self::Aarch64 => "qemu-system-aarch64",
        }
    }

    fn machine(self) -> &'static str {
        match self {
            Self::X86_64 => "q35",
            Self::Aarch64 => "virt,gic-version=max",
        }
    }

    fn console(self) -> &'static str {
        match self {
            Self::X86_64 => "ttyS0",
            Self::Aarch64 => "ttyAMA0",
        }
    }
}

/// The QEMU variant of a container image reference: `repo:tag` → `repo:qemu-tag`.
/// References already tagged `qemu-…` are used as they are.
pub fn disk_image(image: &str) -> String {
    let image = image.split('@').next().unwrap_or(image);
    let slash = image.rfind('/').map(|i| i + 1).unwrap_or(0);
    let (repo, tag) = match image[slash..].rfind(':') {
        Some(i) => (&image[..slash + i], &image[slash + i + 1..]),
        None => (image, "latest"),
    };
    if tag.starts_with("qemu-") {
        format!("{repo}:{tag}")
    } else {
        format!("{repo}:qemu-{tag}")
    }
}

/// A folder name for an image reference.
fn image_dir_name(image: &str) -> String {
    image.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

/// What QEMU needs to boot an image.
struct Base {
    disk: PathBuf,
    kernel: PathBuf,
    initrd: PathBuf,
}

impl Base {
    fn in_dir(dir: &Path) -> Self {
        Self { disk: dir.join("disk.qcow2"), kernel: dir.join("vmlinuz"), initrd: dir.join("initrd.img") }
    }
}

async fn run(bin: &str, args: &[&str]) -> anyhow::Result<String> {
    let out = tokio::process::Command::new(bin)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("cannot run {bin}: {e}"))?;
    if !out.status.success() {
        anyhow::bail!("{bin} {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

impl Qemu {
    pub async fn new(cfg: QemuConfig, network: String, data_dir: &Path) -> anyhow::Result<Self> {
        let arch = Arch::here()?;
        let mut cfg = cfg;
        if cfg.qemu_bin.is_empty() {
            cfg.qemu_bin = arch.qemu().into();
        }
        run(&cfg.qemu_bin, &["--version"]).await?;
        run(&cfg.img_bin, &["--version"]).await?;
        let kvm = std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok();
        if kvm {
            tracing::info!("qemu provider: using KVM");
        } else {
            tracing::warn!("qemu provider: /dev/kvm is not usable, so computers run emulated (slow)");
        }
        let root = data_dir.join("qemu");
        for d in ["images", "vms", "snapshots"] {
            std::fs::create_dir_all(root.join(d))?;
        }
        // Whole-node computers need Docker; without it this node just cannot make them.
        let host = match docker::Docker::new(cfg.docker_bin.clone(), network, cfg.default_image.clone(), data_dir).await
        {
            Ok(d) => Some(d),
            Err(e) => {
                tracing::warn!("qemu provider: no whole-node computers on this node: {e:#}");
                None
            }
        };
        let state = StateFile::load(&root)?;
        Ok(Self { cfg, arch, kvm, root, state, host, pulling: Mutex::new(()) })
    }

    fn vm_dir(&self, id: Uuid) -> PathBuf {
        self.root.join("vms").join(id.to_string())
    }

    fn snapshot_path(&self, id: Uuid) -> PathBuf {
        self.root.join("snapshots").join(format!("{id}.qcow2"))
    }

    /// Whether a computer is Docker's: a whole-node computer, or a container from when
    /// this node ran the docker provider (those keep working).
    async fn in_docker(&self, id: Uuid) -> bool {
        match &self.host {
            Some(h) => !self.state.vms.lock().await.contains_key(&id) && h.has(id).await,
            None => false,
        }
    }

    fn host(&self) -> anyhow::Result<&docker::Docker> {
        self.host.as_ref().ok_or_else(|| anyhow::anyhow!("this node has no Docker, so no whole-node computers"))
    }

    /// The boot files of a container image's QEMU variant, downloaded the first time.
    async fn base(&self, image: &str) -> anyhow::Result<Base> {
        let disk_ref = disk_image(image);
        let dir = self.root.join("images").join(image_dir_name(&disk_ref));
        let ready = dir.join("ready");
        if ready.exists() {
            return Ok(Base::in_dir(&dir));
        }
        let _one = self.pulling.lock().await;
        if ready.exists() {
            return Ok(Base::in_dir(&dir));
        }
        let docker = &self.cfg.docker_bin;
        // An image built or loaded on this host is used as it is.
        let pulled = run(docker, &["image", "inspect", "-f", "{{.Id}}", &disk_ref]).await.is_err();
        if pulled {
            tracing::info!("pulling disk image {disk_ref}");
            run(docker, &["pull", "-q", &disk_ref])
                .await
                .map_err(|e| anyhow::anyhow!("image {image} has no QEMU disk image {disk_ref}: {e}"))?;
        }
        let tmp = self.root.join("images").join(format!(".tmp-{}", Uuid::new_v4()));
        let box_name = format!("gx-qemu-extract-{}", Uuid::new_v4());
        let copied = async {
            // The image has no command; create never runs one.
            run(docker, &["create", "--name", &box_name, &disk_ref, "/gx"]).await?;
            tokio::fs::create_dir_all(&tmp).await?;
            run(docker, &["cp", &format!("{box_name}:/gx/."), &tmp.to_string_lossy()]).await
        }
        .await;
        let _ = run(docker, &["rm", "-f", &box_name]).await;
        // The files are all the node needs; drop a pulled image to save the space twice over.
        if pulled {
            let _ = run(docker, &["rmi", &disk_ref]).await;
        }
        if let Err(e) = copied {
            let _ = tokio::fs::remove_dir_all(&tmp).await;
            return Err(e.context(format!("cannot unpack {disk_ref}")));
        }
        let base = Base::in_dir(&tmp);
        for f in [&base.disk, &base.kernel, &base.initrd] {
            if !f.is_file() {
                let _ = tokio::fs::remove_dir_all(&tmp).await;
                anyhow::bail!(
                    "{disk_ref} is not a QEMU disk image (no /gx/{})",
                    f.file_name().unwrap_or_default().to_string_lossy()
                );
            }
        }
        // Overlays depend on the disk never changing.
        set_mode(&base.disk, 0o444).await?;
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::rename(&tmp, &dir).await?;
        tokio::fs::write(&ready, &disk_ref).await?;
        Ok(Base::in_dir(&dir))
    }

    /// Settings the guest reads from fw_cfg: NUL-separated `KEY=value` entries.
    async fn write_env(&self, dir: &Path, rec: &VmRecord) -> anyhow::Result<PathBuf> {
        let mut env = format!("GX_VM_TOKEN={}\0", rec.token);
        for (k, v) in &rec.spec.env {
            env.push_str(&format!("{k}={v}\0"));
        }
        let path = dir.join("env");
        tokio::fs::write(&path, env).await?;
        set_mode(&path, 0o600).await?;
        Ok(path)
    }

    /// The running QEMU of a computer, if any.
    async fn pid(&self, id: Uuid) -> Option<i32> {
        let pid: i32 = tokio::fs::read_to_string(self.vm_dir(id).join("qemu.pid")).await.ok()?.trim().parse().ok()?;
        // The pid must still be this computer's QEMU, not a process that took the number.
        let cmdline = tokio::fs::read(format!("/proc/{pid}/cmdline")).await.ok()?;
        let needle = format!("gx-vm-{id}");
        String::from_utf8_lossy(&cmdline).contains(&needle).then_some(pid)
    }

    /// Boot the computer; with `wait`, until gx-vm answers.
    async fn launch(&self, id: Uuid, rec: &mut VmRecord, wait: bool) -> anyhow::Result<()> {
        if self.pid(id).await.is_some() {
            return Ok(());
        }
        let dir = self.vm_dir(id);
        let image = rec.spec.image.clone().unwrap_or_else(|| self.cfg.default_image.clone());
        let base = self.base(&image).await?;
        let env = self.write_env(&dir, rec).await?;
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        rec.port = Some(port);
        let name = format!("gx-vm-{id}");
        // As the docker provider names it, without the dash a cut can leave (invalid at the end).
        let hostname = name[..name.len().min(20)].trim_end_matches('-');
        let cpus = (rec.spec.cpus.ceil() as u32).clamp(1, 256).to_string();
        let mem = rec.spec.memory_mb.max(512).to_string();
        let accel = if self.kvm { "kvm" } else { "tcg" };
        let machine = format!("{},accel={accel}", self.arch.machine());
        let cpu = if self.kvm { "host" } else { "max" };
        let append =
            format!("root=/dev/vda rw console={} net.ifnames=0 systemd.hostname={hostname} quiet", self.arch.console());
        let p = |f: &str| dir.join(f).to_string_lossy().into_owned();
        let args: Vec<String> = vec![
            "-name".into(),
            name.clone(),
            "-machine".into(),
            machine,
            "-cpu".into(),
            cpu.into(),
            "-smp".into(),
            cpus,
            "-m".into(),
            mem,
            "-kernel".into(),
            base.kernel.to_string_lossy().into(),
            "-initrd".into(),
            base.initrd.to_string_lossy().into(),
            "-append".into(),
            append,
            "-drive".into(),
            format!("file={},if=none,id=disk,format=qcow2,discard=unmap", p("disk.qcow2")),
            "-device".into(),
            "virtio-blk-pci,drive=disk".into(),
            "-netdev".into(),
            format!("user,id=net,hostfwd=tcp:127.0.0.1:{port}-:{}", gx_proto::VM_PORT),
            "-device".into(),
            "virtio-net-pci,netdev=net,romfile=".into(),
            "-device".into(),
            "virtio-rng-pci".into(),
            "-fw_cfg".into(),
            format!("name=opt/gx/env,file={}", env.to_string_lossy()),
            "-qmp".into(),
            format!("unix:{},server=on,wait=off", p("qmp.sock")),
            "-display".into(),
            "none".into(),
            "-monitor".into(),
            "none".into(),
            "-serial".into(),
            format!("file:{}", p("console.log")),
            "-pidfile".into(),
            p("qemu.pid"),
            "-daemonize".into(),
        ];
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run(&self.cfg.qemu_bin, &refs).await?;
        rec.stopped = false;
        self.save(id, rec).await?;
        if wait {
            self.wait_healthy(id, port).await?;
        }
        Ok(())
    }

    /// Wait until gx-vm in the guest answers, as the server calls it right after.
    async fn wait_healthy(&self, id: Uuid, port: u16) -> anyhow::Result<()> {
        let url = format!("http://127.0.0.1:{port}/healthz");
        let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(3)).build()?;
        // Emulated CPUs boot slowly.
        let secs = if self.kvm { 90 } else { 600 };
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
        while tokio::time::Instant::now() < deadline {
            if http.get(&url).send().await.is_ok_and(|r| r.status().is_success()) {
                return Ok(());
            }
            if self.pid(id).await.is_none() {
                anyhow::bail!("the virtual machine stopped while booting: {}", self.console_tail(id).await);
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        anyhow::bail!("the computer did not answer within {secs} seconds of booting: {}", self.console_tail(id).await)
    }

    async fn console_tail(&self, id: Uuid) -> String {
        let log = tokio::fs::read(self.vm_dir(id).join("console.log")).await.unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(5)..].join(" | ")
    }

    async fn save(&self, id: Uuid, rec: &VmRecord) -> anyhow::Result<()> {
        let mut vms = self.state.vms.lock().await;
        vms.insert(id, rec.clone());
        self.state.save(&vms).await
    }

    async fn record(&self, id: Uuid) -> anyhow::Result<VmRecord> {
        self.state
            .vms
            .lock()
            .await
            .get(&id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unknown computer {id} on this node"))
    }

    /// Send QMP commands in order; each must succeed.
    async fn qmp(&self, id: Uuid, commands: &[&str]) -> anyhow::Result<()> {
        let sock = self.vm_dir(id).join("qmp.sock");
        let stream = tokio::net::UnixStream::connect(&sock).await?;
        let (r, mut w) = stream.into_split();
        let mut lines = BufReader::new(r).lines();
        lines.next_line().await?; // greeting
        for cmd in std::iter::once("qmp_capabilities").chain(commands.iter().copied()) {
            w.write_all(format!("{{\"execute\":\"{cmd}\"}}\n").as_bytes()).await?;
            loop {
                let line = lines.next_line().await?.ok_or_else(|| anyhow::anyhow!("QMP closed"))?;
                let v: serde_json::Value = serde_json::from_str(&line)?;
                if v.get("return").is_some() {
                    break;
                }
                if let Some(e) = v.get("error") {
                    anyhow::bail!("QMP {cmd}: {}", e["desc"].as_str().unwrap_or("failed"));
                }
                // Events come in between.
            }
        }
        Ok(())
    }

    /// Ask the guest to power off, then make sure QEMU is gone.
    async fn halt(&self, id: Uuid) -> anyhow::Result<()> {
        let Some(pid) = self.pid(id).await else { return Ok(()) };
        if self.qmp(id, &["system_powerdown"]).await.is_ok() {
            for _ in 0..30 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if self.pid(id).await.is_none() {
                    return Ok(());
                }
            }
        }
        let _ = self.qmp(id, &["quit"]).await;
        for _ in 0..10 {
            if self.pid(id).await.is_none() {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        // SAFETY: kill(2) on a pid checked to be this computer's QEMU just now.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        Ok(())
    }
}

async fn set_mode(path: &Path, mode: u32) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).await?;
    }
    Ok(())
}

#[async_trait]
impl VmProvider for Qemu {
    fn name(&self) -> &'static str {
        "qemu"
    }

    fn features(&self) -> Vec<String> {
        let mut f = vec![
            gx_proto::node::FEATURE_SNAPSHOTS.to_string(),
            gx_proto::node::FEATURE_BROWSER_VAULT.to_string(),
            gx_proto::node::FEATURE_FRAMES_DESKTOP_FILL.to_string(),
            gx_proto::node::FEATURE_GUI_TOOLS.to_string(),
        ];
        if self.host.is_some() {
            f.push(gx_proto::node::FEATURE_HOST_COMPUTER.into());
        }
        f
    }

    async fn create(&self, vm_id: Uuid, spec: &VmSpec, token: &str) -> anyhow::Result<()> {
        if spec.host {
            return self.host()?.create(vm_id, spec, token).await;
        }
        // Keep the image the computer was made from, should the node's default change.
        let image = spec.image.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| self.cfg.default_image.clone());
        let base = self.base(&image).await?;
        let dir = self.vm_dir(vm_id);
        tokio::fs::create_dir_all(&dir).await?;
        let disk = dir.join("disk.qcow2");
        let size = format!("{}G", self.cfg.disk_gb.max(1));
        run(
            &self.cfg.img_bin,
            &[
                "create",
                "-q",
                "-f",
                "qcow2",
                "-F",
                "qcow2",
                "-b",
                &base.disk.to_string_lossy(),
                &disk.to_string_lossy(),
                &size,
            ],
        )
        .await?;
        let mut rec = VmRecord {
            token: token.into(),
            spec: VmSpec { image: Some(image), ..spec.clone() },
            port: None,
            stopped: false,
        };
        self.save(vm_id, &rec).await?;
        self.launch(vm_id, &mut rec, true).await
    }

    async fn start(&self, vm_id: Uuid) -> anyhow::Result<()> {
        if self.in_docker(vm_id).await {
            return self.host()?.start(vm_id).await;
        }
        let mut rec = self.record(vm_id).await?;
        self.launch(vm_id, &mut rec, true).await
    }

    async fn stop(&self, vm_id: Uuid) -> anyhow::Result<()> {
        if self.in_docker(vm_id).await {
            return self.host()?.stop(vm_id).await;
        }
        let mut rec = self.record(vm_id).await?;
        self.halt(vm_id).await?;
        rec.stopped = true;
        self.save(vm_id, &rec).await
    }

    async fn destroy(&self, vm_id: Uuid) -> anyhow::Result<()> {
        if self.in_docker(vm_id).await {
            return self.host()?.destroy(vm_id).await;
        }
        self.halt(vm_id).await?;
        let _ = tokio::fs::remove_dir_all(self.vm_dir(vm_id)).await;
        let mut vms = self.state.vms.lock().await;
        vms.remove(&vm_id);
        self.state.save(&vms).await
    }

    async fn endpoint(&self, vm_id: Uuid) -> anyhow::Result<Endpoint> {
        if self.in_docker(vm_id).await {
            return self.host()?.endpoint(vm_id).await;
        }
        let rec = self.record(vm_id).await?;
        if rec.stopped || self.pid(vm_id).await.is_none() {
            anyhow::bail!("computer {vm_id} is not running");
        }
        let port = rec.port.ok_or_else(|| anyhow::anyhow!("computer {vm_id} has no port"))?;
        Ok(Endpoint { base: format!("http://127.0.0.1:{port}"), token: rec.token })
    }

    async fn list(&self) -> anyhow::Result<Vec<VmReport>> {
        let vms = self.state.vms.lock().await.clone();
        let mut out = Vec::with_capacity(vms.len());
        for (id, rec) in vms {
            let state = if rec.stopped {
                VmState::Stopped
            } else if self.pid(id).await.is_some() {
                VmState::Running
            } else if !self.vm_dir(id).join("disk.qcow2").exists() {
                VmState::Missing
            } else {
                VmState::Error
            };
            out.push(VmReport { vm_id: id, state });
        }
        if let Some(h) = &self.host {
            out.extend(h.list().await?);
        }
        Ok(out)
    }

    async fn snapshot(&self, vm_id: Uuid, snapshot_id: Uuid) -> anyhow::Result<u64> {
        if self.in_docker(vm_id).await {
            return self.host()?.snapshot(vm_id, snapshot_id).await;
        }
        self.record(vm_id).await?;
        let disk = self.vm_dir(vm_id).join("disk.qcow2");
        let to = self.snapshot_path(snapshot_id);
        let tmp = to.with_extension("qcow2.tmp");
        // A paused guest writes nothing, so the copy is consistent (as after a power cut).
        let running = self.pid(vm_id).await.is_some();
        if running {
            self.qmp(vm_id, &["stop"]).await?;
        }
        let copied = run(
            &self.cfg.img_bin,
            &["convert", "-U", "-O", "qcow2", "-f", "qcow2", &disk.to_string_lossy(), &tmp.to_string_lossy()],
        )
        .await;
        if running {
            if let Err(e) = self.qmp(vm_id, &["cont"]).await {
                tracing::warn!(%vm_id, "could not resume the computer after a snapshot: {e:#}");
            }
        }
        if let Err(e) = copied {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
        tokio::fs::rename(&tmp, &to).await?;
        Ok(tokio::fs::metadata(&to).await?.len())
    }

    async fn restore(&self, vm_id: Uuid, snapshot_id: Uuid) -> anyhow::Result<()> {
        if self.in_docker(vm_id).await {
            return self.host()?.restore(vm_id, snapshot_id).await;
        }
        let mut rec = self.record(vm_id).await?;
        let from = self.snapshot_path(snapshot_id);
        if !from.is_file() {
            anyhow::bail!("snapshot {snapshot_id} is not on this node");
        }
        self.halt(vm_id).await?;
        // The computer gets its own copy, so the snapshot can be deleted later.
        let disk = self.vm_dir(vm_id).join("disk.qcow2");
        let tmp = disk.with_extension("qcow2.tmp");
        tokio::fs::copy(&from, &tmp).await?;
        set_mode(&tmp, 0o644).await?;
        tokio::fs::rename(&tmp, &disk).await?;
        let size = format!("{}G", self.cfg.disk_gb.max(1));
        // Snapshots are as large as the disk was; never shrink.
        let _ = run(&self.cfg.img_bin, &["resize", "-q", "-f", "qcow2", &disk.to_string_lossy(), &size]).await;
        self.launch(vm_id, &mut rec, true).await
    }

    async fn delete_snapshot(&self, snapshot_id: Uuid) -> anyhow::Result<()> {
        match tokio::fs::remove_file(self.snapshot_path(snapshot_id)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => match &self.host {
                Some(h) => h.delete_snapshot(snapshot_id).await,
                None => Ok(()),
            },
            Err(e) => Err(e.into()),
        }
    }

    async fn recover(&self) -> anyhow::Result<()> {
        let vms = self.state.vms.lock().await.clone();
        for (id, mut rec) in vms {
            if rec.stopped || self.pid(id).await.is_some() {
                continue;
            }
            // Not waiting for each to boot: the node connects meanwhile.
            if let Err(e) = self.launch(id, &mut rec, false).await {
                tracing::warn!(%id, "could not restart computer: {e:#}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::disk_image;

    #[test]
    fn qemu_variant_of_an_image() {
        assert_eq!(disk_image("ghcr.io/pixelzx0/genesis-x-vm:server"), "ghcr.io/pixelzx0/genesis-x-vm:qemu-server");
        assert_eq!(
            disk_image("ghcr.io/pixelzx0/genesis-x-vm:kali-desktop-0.4.5"),
            "ghcr.io/pixelzx0/genesis-x-vm:qemu-kali-desktop-0.4.5"
        );
        assert_eq!(disk_image("localhost:5000/vm"), "localhost:5000/vm:qemu-latest");
        assert_eq!(disk_image("repo/vm:qemu-server"), "repo/vm:qemu-server");
        assert_eq!(disk_image("repo/vm:server@sha256:abc"), "repo/vm:qemu-server");
    }
}
