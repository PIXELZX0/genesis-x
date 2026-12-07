mod browser;
mod desktop;
mod exec;
mod fs;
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
use gx_proto::guest::{GuestOutput, GuestRequest};
use std::{path::PathBuf, sync::Arc};

#[derive(Parser, Debug)]
#[command(about = "Genesis X guest agent (runs inside a VM)")]
struct Args {
    /// Address to listen on.
    #[arg(long, env = "GX_GUEST_LISTEN", default_value = "0.0.0.0:7070")]
    listen: String,
    /// Default working directory for tools; relative paths resolve against it.
    #[arg(long, env = "GX_GUEST_ROOT")]
    root: Option<PathBuf>,
    /// Shared secret the node must present. Empty disables auth (development only).
    #[arg(long, env = "GX_GUEST_TOKEN", default_value = "", hide_env_values = true)]
    token: String,
}

pub struct Guest {
    pub root: PathBuf,
    pub token: String,
    pub browser: browser::Browser,
    pub mcp: mcp::McpHost,
}

pub type Shared = Arc<Guest>;

impl Guest {
    /// Resolve a (possibly relative) path against the guest root.
    pub fn resolve(&self, path: &str) -> PathBuf {
        let p = PathBuf::from(path);
        if p.is_absolute() {
            p
        } else {
            self.root.join(p)
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    let root = match args.root {
        Some(r) => r,
        None => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into()),
    };
    std::fs::create_dir_all(&root)?;
    if args.token.is_empty() {
        tracing::warn!("GX_GUEST_TOKEN is empty: guest API is unauthenticated");
    }
    let guest = Arc::new(Guest {
        root: root.clone(),
        token: args.token,
        browser: browser::Browser::default(),
        mcp: mcp::McpHost::default(),
    });

    let app = Router::new()
        .route("/rpc", post(rpc))
        .route("/pty", get(streams::pty))
        .route("/vnc", get(streams::vnc))
        .layer(middleware::from_fn_with_state(guest.clone(), auth))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(guest);

    let listener = tokio::net::TcpListener::bind(&args.listen).await?;
    tracing::info!(listen = %args.listen, root = %root.display(), "gx-guest ready");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn auth(State(g): State<Shared>, req: Request, next: Next) -> Result<Response, StatusCode> {
    if g.token.is_empty() {
        return Ok(next.run(req).await);
    }
    let header = req.headers().get(gx_proto::GUEST_TOKEN_HEADER).and_then(|v| v.to_str().ok()).map(str::to_owned);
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

async fn rpc(State(g): State<Shared>, Json(req): Json<GuestRequest>) -> Json<GuestOutput> {
    Json(dispatch(&g, req).await.unwrap_or_else(|e| GuestOutput::error(format!("{e:#}"))))
}

async fn dispatch(g: &Shared, req: GuestRequest) -> anyhow::Result<GuestOutput> {
    match req {
        GuestRequest::Exec { command, cwd, timeout_ms, env } => {
            let cwd = cwd.map(|c| g.resolve(&c)).unwrap_or_else(|| g.root.clone());
            exec::run(&command, &cwd, timeout_ms, &env).await
        }
        GuestRequest::ReadFile { path, offset, limit } => fs::read(&g.resolve(&path), offset, limit).await,
        GuestRequest::WriteFile { path, content } => fs::write(&g.resolve(&path), &content).await,
        GuestRequest::EditFile { path, old_string, new_string, replace_all } => {
            fs::edit(&g.resolve(&path), &old_string, &new_string, replace_all).await
        }
        GuestRequest::Glob { pattern, path } => {
            let base = path.map(|p| g.resolve(&p)).unwrap_or_else(|| g.root.clone());
            fs::glob(base, pattern).await
        }
        GuestRequest::Grep { pattern, path, glob, case_insensitive } => {
            let base = path.map(|p| g.resolve(&p)).unwrap_or_else(|| g.root.clone());
            fs::grep(base, pattern, glob, case_insensitive).await
        }
        GuestRequest::ListDir { path } => fs::list(&g.resolve(&path)).await,
        GuestRequest::Desktop { action } => desktop::run(action).await,
        GuestRequest::Browser { action } => g.browser.run(action).await,
        GuestRequest::McpCall { server, command, args, env, message } => {
            g.mcp.call(&server, &command, &args, &env, &g.root, message).await
        }
        GuestRequest::Info => Ok(info(g).await),
    }
}

async fn info(g: &Shared) -> GuestOutput {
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
        "browser": browser::find_chromium().is_some(),
        "version": env!("CARGO_PKG_VERSION"),
    });
    GuestOutput { text: data.to_string(), data: Some(data), ..Default::default() }
}
