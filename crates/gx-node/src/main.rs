mod conn;
mod provider;

use clap::{Parser, ValueEnum};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ProviderArg {
    /// Containers via the docker CLI.
    Docker,
    /// Containers via the podman CLI.
    Podman,
    /// QEMU virtual machines, each with its own kernel (KVM when /dev/kvm is usable).
    Qemu,
    /// gx-vm processes on this host, no isolation (development only, or a whole-node computer).
    Local,
}

#[derive(Parser, Debug)]
#[command(about = "Genesis X node: runs computers for the control plane")]
pub struct Args {
    /// Control plane URL, e.g. https://genesis.example.com or http://127.0.0.1:8080
    #[arg(long, env = "GX_SERVER")]
    server: String,
    /// Node join token issued in the panel (Nodes > Add node).
    #[arg(long, env = "GX_NODE_TOKEN", hide_env_values = true)]
    token: String,
    /// Display name; defaults to the hostname.
    #[arg(long, env = "GX_NODE_NAME")]
    name: Option<String>,
    #[arg(long, value_enum, env = "GX_NODE_PROVIDER", default_value = "docker")]
    provider: ProviderArg,
    /// Labels used for placement, e.g. region=seoul,gpu=a10
    #[arg(long, env = "GX_NODE_LABELS", default_value = "")]
    labels: String,
    #[arg(long, env = "GX_NODE_DATA", default_value = "/var/lib/genesis-x/node")]
    data_dir: PathBuf,
    /// Default computer image (docker/podman; qemu uses its QEMU variant, tagged qemu-<tag>).
    #[arg(long, env = "GX_VM_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x-vm:server")]
    image: String,
    /// Container network for computers (docker/podman).
    #[arg(long, env = "GX_NODE_NETWORK", default_value = "gx-net")]
    network: String,
    /// QEMU system emulator (qemu provider); empty: qemu-system-<this machine's arch>.
    #[arg(long, env = "GX_QEMU_BIN", default_value = "")]
    qemu_bin: String,
    /// qemu-img (qemu provider).
    #[arg(long, env = "GX_QEMU_IMG", default_value = "qemu-img")]
    qemu_img: String,
    /// Disk size of each computer in GB (qemu provider). Disks are sparse.
    #[arg(long, env = "GX_QEMU_DISK_GB", default_value_t = 40)]
    qemu_disk_gb: u32,
    /// gx-vm binary (local provider).
    #[arg(long, env = "GX_VM_BIN", default_value = "gx-vm")]
    vm_bin: PathBuf,
    /// Maximum number of computers this node accepts (0 = unlimited).
    #[arg(long, env = "GX_NODE_MAX_VMS", default_value_t = 0)]
    max_vms: u32,
    /// Release this node runs, e.g. 0.1.1 (the installer sets it); defaults to the build's version.
    #[arg(long, env = "GX_VERSION")]
    release: Option<String>,
    /// The install script's update folder; when present, the panel can update this node.
    #[arg(long, env = "GX_UPDATE_DIR", default_value = gx_proto::update::DEFAULT_DIR)]
    update_dir: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    let provider: Arc<dyn provider::VmProvider> = match args.provider {
        ProviderArg::Docker | ProviderArg::Podman => {
            let bin = if matches!(args.provider, ProviderArg::Podman) { "podman" } else { "docker" };
            Arc::new(
                provider::docker::Docker::new(bin.into(), args.network.clone(), args.image.clone(), &args.data_dir)
                    .await?,
            )
        }
        ProviderArg::Qemu => Arc::new(
            provider::qemu::Qemu::new(
                provider::qemu::QemuConfig {
                    qemu_bin: args.qemu_bin.clone(),
                    img_bin: args.qemu_img.clone(),
                    docker_bin: "docker".into(),
                    default_image: args.image.clone(),
                    disk_gb: args.qemu_disk_gb,
                },
                args.network.clone(),
                &args.data_dir,
            )
            .await?,
        ),
        ProviderArg::Local => Arc::new(provider::local::Local::new(resolve_bin(&args.vm_bin), &args.data_dir)?),
    };
    provider.recover().await?;
    let labels: HashMap<String, String> = args
        .labels
        .split(',')
        .filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect();
    let name = args.name.clone().unwrap_or_else(|| {
        std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).unwrap_or_else(|_| "node".into())
    });
    let mut capacity = provider::host_capacity();
    capacity.vms = args.max_vms;
    let version =
        args.release.filter(|v| !v.is_empty() && v != "latest").unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());
    let cfg = conn::Config {
        server: args.server,
        token: args.token,
        name,
        labels,
        capacity,
        version,
        update_dir: args.update_dir,
    };
    conn::run(cfg, provider).await
}

/// Prefer a gx-vm next to this binary when a bare name is given.
fn resolve_bin(p: &std::path::Path) -> PathBuf {
    if p.components().count() == 1 {
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) {
            let cand = dir.join(p);
            if cand.is_file() {
                return cand;
            }
        }
    }
    p.to_path_buf()
}
