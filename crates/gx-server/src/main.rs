// sqlx row tuples are clearer inline than as one-off type aliases.
#![allow(clippy::type_complexity)]

mod api;
mod audit;
mod auth;
mod channels;
mod crypto;
mod devices;
mod error;
mod gateway;
mod hub;
mod imap;
mod looks;
mod mail;
mod mailhost;
mod mcp_oauth;
mod plugin_api;
mod plugins;
mod rbac;
mod runtime;
mod s3;
mod scheduler;
mod state;
mod transfer;
mod vault;
mod vmops;
mod web;
mod webauthn;
mod widget_components;
mod widgets;

use clap::Parser;
use state::{AppState, Config, Inner};
use std::{path::PathBuf, sync::Arc};
use tokio::signal::unix::{signal, SignalKind};
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "gx-server", version, about = "Genesis X control plane")]
struct Args {
    /// PostgreSQL connection string.
    #[arg(long, env = "GX_DATABASE_URL", default_value = "postgres:///genesis_x?host=/var/run/postgresql")]
    database_url: String,
    #[arg(long, env = "GX_BIND", default_value = "0.0.0.0:8080")]
    bind: String,
    /// Externally reachable URL (used for node commands, webhook URLs, origin checks).
    #[arg(long, env = "GX_PUBLIC_URL", default_value = "http://localhost:8080")]
    public_url: String,
    /// 32-byte base64 key encrypting stored secrets. If unset, a key file in the data dir is used.
    #[arg(long, env = "GX_MASTER_KEY", hide_env_values = true)]
    master_key: Option<String>,
    /// Start even when the master key opens none of the stored secrets (the key is lost).
    #[arg(long, env = "GX_ALLOW_UNREADABLE_SECRETS", default_value_t = false, action = clap::ArgAction::Set)]
    allow_unreadable_secrets: bool,
    #[arg(long, env = "GX_DATA_DIR", default_value = "./data")]
    data_dir: PathBuf,
    /// Allow anyone to create an account (the first account always can, and becomes admin).
    #[arg(long, env = "GX_ALLOW_SIGNUP", default_value_t = true, action = clap::ArgAction::Set)]
    allow_signup: bool,
    /// Image for new VMs when none is given (the headless "server" variant). Default:
    /// the release's own tag (see `vm_image`).
    #[arg(long, env = "GX_DEFAULT_IMAGE")]
    default_image: Option<String>,
    /// Image for VMs with a graphical desktop.
    #[arg(long, env = "GX_DESKTOP_IMAGE")]
    desktop_image: Option<String>,
    /// Kali Linux image for new VMs, offered next to the default.
    #[arg(long, env = "GX_KALI_IMAGE")]
    kali_image: Option<String>,
    /// Kali Linux image for VMs with a graphical desktop.
    #[arg(long, env = "GX_KALI_DESKTOP_IMAGE")]
    kali_desktop_image: Option<String>,
    /// Image that contains gx-node, shown in the "Add node" command.
    #[arg(long, env = "GX_NODE_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x:latest")]
    node_image: String,
    /// Release this server runs, e.g. 0.1.0-beta.1 (the installer sets it). The "Add node"
    /// install command then installs nodes of the same release.
    #[arg(long, env = "GX_VERSION")]
    release: Option<String>,
    /// The install script's update folder; when present, the panel can update this server.
    #[arg(long, env = "GX_UPDATE_DIR", default_value = gx_proto::update::DEFAULT_DIR)]
    update_dir: PathBuf,
    /// Join token of a node on this host that the installer set up; the server registers
    /// it on start, so that node can join before anyone has signed in.
    #[arg(long, env = "GX_LOCAL_NODE_TOKEN", hide_env_values = true)]
    local_node_token: Option<String>,
    /// Name of that node.
    #[arg(long, env = "GX_LOCAL_NODE_NAME", default_value = "local-docker")]
    local_node_name: String,
    /// The official plugin repository, added to every organization (GitHub owner/repo;
    /// empty for none).
    #[arg(long, env = "GX_PLUGIN_REPO", default_value = "PIXELZX0/genesis-x-plugins")]
    plugin_repo: String,
    /// iOS apps (`TEAMID.bundle.id`, comma-separated) that may use passkeys for this
    /// server's domain, served in /.well-known/apple-app-site-association.
    #[arg(long, env = "GX_IOS_APP_IDS", default_value = "")]
    ios_app_ids: String,
    /// Agent runs executed concurrently by this server.
    #[arg(long, env = "GX_WORKERS", default_value_t = 32)]
    workers: usize,
    /// When told to stop, how long agent runs may take to finish their current step
    /// before it is given up. They go on after the restart either way. Keep the
    /// supervisor's kill timeout (Compose: stop_grace_period) above this.
    #[arg(long, env = "GX_SHUTDOWN_SECS", default_value_t = 60)]
    shutdown_secs: u64,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()))
        .init();
    let args = Args::parse();

    std::fs::create_dir_all(&args.data_dir)?;
    let key_file = args.data_dir.join("master.key");
    let had_key_file = key_file.exists();
    let crypto = crypto::Crypto::load(args.master_key.as_deref(), &key_file)?;
    let db = sqlx::postgres::PgPoolOptions::new().max_connections(32).connect(&args.database_url).await?;
    sqlx::migrate!("../../migrations").run(&db).await?;
    if let Some(what) = crypto.unreadable_stored(&db).await? {
        let msg = format!(
            "the master key does not open the stored {what}: they were sealed with another key. Start with the \
             GX_MASTER_KEY (or {}) used before; if that key is lost, set GX_ALLOW_UNREADABLE_SECRETS=true to start \
             anyway and enter those secrets again",
            key_file.display()
        );
        if !args.allow_unreadable_secrets {
            // A key file made just now is not the key: leave no file behind to be taken for it.
            if !had_key_file {
                let _ = std::fs::remove_file(&key_file);
            }
            anyhow::bail!(msg);
        }
        tracing::warn!("{msg}");
    }
    // Nothing is connected yet.
    sqlx::query("UPDATE nodes SET status = 'offline' WHERE status = 'online'").execute(&db).await?;
    if let Some(tok) = args.local_node_token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        api::nodes::register_local(&db, tok, args.local_node_name.trim()).await?;
    }

    let release = args.release.clone().filter(|v| !v.is_empty() && v != "latest");
    let st = AppState(Arc::new(Inner {
        rooms: Default::default(),
        db,
        crypto,
        hub: Default::default(),
        devices: Default::default(),
        runtime: Default::default(),
        cfg: Config {
            secure_cookies: args.public_url.starts_with("https://"),
            public_url: args.public_url.clone(),
            allow_signup: args.allow_signup,
            default_image: vm_image(args.default_image, "server", release.as_deref()),
            desktop_image: vm_image(args.desktop_image, "desktop", release.as_deref()),
            kali_image: vm_image(args.kali_image, "kali", release.as_deref()),
            kali_desktop_image: vm_image(args.kali_desktop_image, "kali-desktop", release.as_deref()),
            node_image: args.node_image,
            release,
            update_dir: args.update_dir,
            plugin_repo: Some(args.plugin_repo.trim().to_string()).filter(|r| !r.is_empty()),
            ios_app_ids: args
                .ios_app_ids
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect(),
        },
    }));
    runtime::recover(&st).await?;
    st.hub.expect_nodes(std::time::Duration::from_secs(45));
    runtime::evals::resume(&st).await?;
    runtime::spawn_workers(st.clone(), args.workers.max(1));
    scheduler::spawn(st.clone());
    channels::spawn(st.clone());
    runtime::review::spawn(st.clone());
    runtime::skill_review::spawn(st.clone());
    runtime::limits::spawn(st.clone());

    let app = api::router()
        .fallback(web::serve)
        .layer(web::compression())
        .layer(axum::extract::DefaultBodyLimit::max(32 << 20))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(st.clone());
    let listener = tokio::net::TcpListener::bind(&args.bind).await?;
    tracing::info!("Genesis X listening on http://{} (public URL {})", args.bind, args.public_url);
    // Set up before serving, so a signal that comes early is not lost.
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    let stop = async {
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
        tracing::info!("stopping");
        // Requests are served and nodes stay connected while runs finish their step; a
        // second signal stops waiting.
        let hurry = async {
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
            }
        };
        runtime::drain(&st, std::time::Duration::from_secs(args.shutdown_secs), hurry).await;
        // For replies on their way to chats and channels.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    };
    // Not axum's graceful shutdown: it waits for event streams that never end.
    tokio::select! {
        r = axum::serve(listener, app) => r?,
        _ = stop => {}
    }
    Ok(())
}

/// The VM image a computer variant uses when no image is configured: the tag of this
/// release (`server-0.7.2`), so a node pulls each release's image once instead of
/// keeping whatever `:server` it pulled first. Without a release, the moving tag.
fn vm_image(given: Option<String>, variant: &str, release: Option<&str>) -> String {
    if let Some(image) = given.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return image;
    }
    match release {
        Some(v) => format!("ghcr.io/pixelzx0/genesis-x-vm:{variant}-{}", v.trim_start_matches('v')),
        None => format!("ghcr.io/pixelzx0/genesis-x-vm:{variant}"),
    }
}

#[cfg(test)]
mod tests {
    use super::vm_image;

    #[test]
    fn vm_image_follows_the_release() {
        assert_eq!(vm_image(None, "server", Some("0.7.2")), "ghcr.io/pixelzx0/genesis-x-vm:server-0.7.2");
        assert_eq!(
            vm_image(None, "kali-desktop", Some("v0.8.0-beta.1")),
            "ghcr.io/pixelzx0/genesis-x-vm:kali-desktop-0.8.0-beta.1"
        );
        assert_eq!(vm_image(None, "desktop", None), "ghcr.io/pixelzx0/genesis-x-vm:desktop");
        assert_eq!(vm_image(Some(" my/img:1 ".into()), "server", Some("0.7.2")), "my/img:1");
        assert_eq!(vm_image(Some(String::new()), "server", None), "ghcr.io/pixelzx0/genesis-x-vm:server");
    }
}
