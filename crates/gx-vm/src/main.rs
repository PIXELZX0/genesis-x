mod browser;
mod desktop;
mod exec;
mod fs;
mod host;
mod mcp;
mod streams;

use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use clap::Parser;
use gx_proto::vm::{VmOutput, VmRequest};
use std::{path::PathBuf, sync::Arc};

#[derive(Parser, Debug)]
#[command(about = "Genesis X computer daemon (runs on each computer)")]
struct Args {
    /// Address to listen on.
    #[arg(long, env = "GX_VM_LISTEN", default_value = "0.0.0.0:7070")]
    listen: String,
    /// Default working directory for tools; relative paths resolve against it.
    #[arg(long, env = "GX_VM_ROOT")]
    root: Option<PathBuf>,
    /// Shared secret the node must present. Empty disables auth (development only).
    #[arg(long, env = "GX_VM_TOKEN", default_value = "", hide_env_values = true)]
    token: String,
    /// Run on the host instead of in this container: after binding the listener, move into
    /// the network, mount, UTS and IPC namespaces of PID 1. The container must share the
    /// host's PID namespace and be privileged (the node starts it so for whole-node computers).
    #[arg(long)]
    enter_host: bool,
}

pub struct Daemon {
    pub root: PathBuf,
    pub token: String,
    pub browser: browser::Browser,
    pub mcp: mcp::McpHost,
}

pub type Shared = Arc<Daemon>;

impl Daemon {
    /// Resolve a (possibly relative) path against the VM root.
    pub fn resolve(&self, path: &str) -> PathBuf {
        let p = PathBuf::from(path);
        if p.is_absolute() {
            p
        } else {
            self.root.join(p)
        }
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    // Bind before entering the host: the socket stays in the container's network, where the
    // node reaches it, while everything the daemon starts runs on the host.
    let listener = std::net::TcpListener::bind(&args.listen)?;
    listener.set_nonblocking(true)?;
    if args.enter_host {
        // setns(2) moves only the calling thread, so this runs before the runtime starts any.
        host::enter()?;
    }
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(serve(args, listener))
}

async fn serve(args: Args, listener: std::net::TcpListener) -> anyhow::Result<()> {
    let root = match args.root {
        Some(r) => r,
        None => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into()),
    };
    std::fs::create_dir_all(&root)?;
    if args.token.is_empty() {
        tracing::warn!("GX_VM_TOKEN is empty: the daemon's API is unauthenticated");
    }
    let daemon = Arc::new(Daemon {
        root: root.clone(),
        token: args.token,
        browser: browser::Browser::default(),
        mcp: mcp::McpHost::default(),
    });

    let app = Router::new()
        .route("/rpc", post(rpc))
        .route("/pty", get(streams::pty))
        .route("/vnc", get(streams::vnc))
        .layer(middleware::from_fn_with_state(daemon.clone(), auth))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(daemon);

    let listener = tokio::net::TcpListener::from_std(listener)?;
    tracing::info!(listen = %args.listen, root = %root.display(), host = args.enter_host, "gx-vm ready");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn auth(State(g): State<Shared>, req: Request, next: Next) -> Result<Response, StatusCode> {
    if g.token.is_empty() {
        return Ok(next.run(req).await);
    }
    let header = req.headers().get(gx_proto::VM_TOKEN_HEADER).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let query =
        req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=").map(str::to_owned)));
    let presented = header.or(query).unwrap_or_default();
    if constant_eq(presented.as_bytes(), g.token.as_bytes()) {
        Ok(next.run(req).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn rpc(State(g): State<Shared>, Json(req): Json<VmRequest>) -> Json<VmOutput> {
    Json(dispatch(&g, req).await.unwrap_or_else(|e| VmOutput::error(format!("{e:#}"))))
}

async fn dispatch(g: &Shared, req: VmRequest) -> anyhow::Result<VmOutput> {
    match req {
        VmRequest::Exec { command, cwd, timeout_ms, env } => {
            let cwd = cwd.map(|c| g.resolve(&c)).unwrap_or_else(|| g.root.clone());
            exec::run(&command, &cwd, timeout_ms, &env).await
        }
        VmRequest::ReadFile { path, offset, limit } => fs::read(&g.resolve(&path), offset, limit).await,
        VmRequest::WriteFile { path, content } => fs::write(&g.resolve(&path), &content).await,
        VmRequest::EditFile { path, old_string, new_string, replace_all } => {
            fs::edit(&g.resolve(&path), &old_string, &new_string, replace_all).await
        }
        VmRequest::Glob { pattern, path } => {
            let base = path.map(|p| g.resolve(&p)).unwrap_or_else(|| g.root.clone());
            fs::glob(base, pattern).await
        }
        VmRequest::Grep { pattern, path, glob, case_insensitive } => {
            let base = path.map(|p| g.resolve(&p)).unwrap_or_else(|| g.root.clone());
            fs::grep(base, pattern, glob, case_insensitive).await
        }
        VmRequest::ListDir { path } => fs::list(&g.resolve(&path)).await,
        VmRequest::Desktop { action } => desktop::run(action).await,
        VmRequest::Browser { mut action } => {
            if let gx_proto::vm::BrowserAction::Upload { paths, .. } = &mut action {
                for p in paths {
                    *p = g.resolve(p).display().to_string();
                }
            }
            g.browser.run(action).await
        }
        VmRequest::McpCall { server, command, args, env, message } => {
            g.mcp.call(&server, &command, &args, &env, &g.root, message).await
        }
        VmRequest::McpStop { server } => {
            Ok(gx_proto::vm::VmOutput::text(if g.mcp.stop(&server).await { "stopped" } else { "not running" }))
        }
        VmRequest::Info => Ok(info(g).await),
    }
}

async fn info(g: &Shared) -> VmOutput {
    let has = |bin: &str| {
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file())).unwrap_or(false)
    };
    let hostname = tokio::fs::read_to_string("/etc/hostname").await.unwrap_or_default();
    let data = serde_json::json!({
        "hostname": hostname.trim(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "root": g.root.display().to_string(),
        "desktop": std::env::var_os("DISPLAY").is_some() && has("xdotool"),
        "browser": browser::available(),
        "version": env!("CARGO_PKG_VERSION"),
    });
    VmOutput { text: data.to_string(), data: Some(data), ..Default::default() }
}
