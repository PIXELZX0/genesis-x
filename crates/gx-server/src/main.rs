// sqlx row tuples are clearer inline than as one-off type aliases.
#![allow(clippy::type_complexity)]

mod api;
mod audit;
mod auth;
mod channels;
mod crypto;
mod error;
mod hub;
mod imap;
mod mail;
mod mailhost;
mod plugins;
mod rbac;
mod runtime;
mod scheduler;
mod state;
mod vault;
mod vmops;
mod web;
mod webauthn;

use clap::Parser;
use state::{AppState, Config, Inner};
use std::{path::PathBuf, sync::Arc};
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
    #[arg(long, env = "GX_DATA_DIR", default_value = "./data")]
    data_dir: PathBuf,
    /// Allow anyone to create an account (the first account always can, and becomes admin).
    #[arg(long, env = "GX_ALLOW_SIGNUP", default_value_t = true, action = clap::ArgAction::Set)]
    allow_signup: bool,
    /// Image for new VMs when none is given (the headless "server" variant).
    #[arg(long, env = "GX_DEFAULT_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x-vm:server")]
    default_image: String,
    /// Image for VMs with a graphical desktop.
    #[arg(long, env = "GX_DESKTOP_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x-vm:desktop")]
    desktop_image: String,
    /// Kali Linux image for new VMs, offered next to the default.
    #[arg(long, env = "GX_KALI_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x-vm:kali")]
    kali_image: String,
    /// Kali Linux image for VMs with a graphical desktop.
    #[arg(long, env = "GX_KALI_DESKTOP_IMAGE", default_value = "ghcr.io/pixelzx0/genesis-x-vm:kali-desktop")]
    kali_desktop_image: String,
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
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()))
        .init();
    let args = Args::parse();

    std::fs::create_dir_all(&args.data_dir)?;
    let crypto = crypto::Crypto::load(args.master_key.as_deref(), &args.data_dir.join("master.key"))?;
    let db = sqlx::postgres::PgPoolOptions::new().max_connections(32).connect(&args.database_url).await?;
    sqlx::migrate!("../../migrations").run(&db).await?;
    // Nothing is connected yet.
    sqlx::query("UPDATE nodes SET status = 'offline' WHERE status = 'online'").execute(&db).await?;
    // Sessions left running by a previous process are re-queued through their task leases.
    if let Some(tok) = args.local_node_token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        api::nodes::register_local(&db, tok, args.local_node_name.trim()).await?;
    }

    let st = AppState(Arc::new(Inner {
        rooms: Default::default(),
        db,
        crypto,
        hub: Default::default(),
        runtime: Default::default(),
        cfg: Config {
            secure_cookies: args.public_url.starts_with("https://"),
            public_url: args.public_url.clone(),
            allow_signup: args.allow_signup,
            default_image: args.default_image,
            desktop_image: args.desktop_image,
            kali_image: args.kali_image,
            kali_desktop_image: args.kali_desktop_image,
            node_image: args.node_image,
            release: args.release.filter(|v| !v.is_empty() && v != "latest"),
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
    runtime::spawn_workers(st.clone(), args.workers.max(1));
    scheduler::spawn(st.clone());
    channels::spawn(st.clone());
    runtime::review::spawn(st.clone());

    let app = api::router()
        .fallback(web::serve)
        .layer(axum::extract::DefaultBodyLimit::max(32 << 20))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(st);
    let listener = tokio::net::TcpListener::bind(&args.bind).await?;
    tracing::info!("Genesis X listening on http://{} (public URL {})", args.bind, args.public_url);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
