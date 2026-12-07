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
    /// gx-guest processes on this host, no isolation (development only).
    Local,
}

#[derive(Parser, Debug)]
#[command(about = "Genesis X node: runs VMs for the control plane")]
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
    /// Default VM image (docker/podman).
    #[arg(long, env = "GX_GUEST_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x-guest:server")]
    image: String,
    /// Container network for VMs (docker/podman).
    #[arg(long, env = "GX_NODE_NETWORK", default_value = "gx-net")]
    network: String,
    /// gx-guest binary (local provider).
    #[arg(long, env = "GX_GUEST_BIN", default_value = "gx-guest")]
    guest_bin: PathBuf,
    /// Maximum number of VMs this node accepts (0 = unlimited).
    #[arg(long, env = "GX_NODE_MAX_VMS", default_value_t = 0)]
    max_vms: u32,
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
        ProviderArg::Local => Arc::new(provider::local::Local::new(resolve_bin(&args.guest_bin), &args.data_dir)?),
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
    conn::run(conn::Config { server: args.server, token: args.token, name, labels, capacity }, provider).await
}

/// Prefer a gx-guest next to this binary when a bare name is given.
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
