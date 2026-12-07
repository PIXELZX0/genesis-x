//! WebSocket streams: `/pty` (interactive shell) and `/vnc` (bridge to the local VNC server).
use crate::Shared;
use axum::{
    extract::{
        ws::{Message, WebSocket},
        Query, State, WebSocketUpgrade,
    },
    response::Response,
};
use futures::{SinkExt, StreamExt};
use gx_proto::guest::PtyControl;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde::Deserialize;
use std::io::{Read, Write};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Deserialize)]
pub struct PtyQuery {
    #[serde(default = "default_cols")]
    cols: u16,
    #[serde(default = "default_rows")]
    rows: u16,
}
fn default_cols() -> u16 {
    120
}
fn default_rows() -> u16 {
    32
}

pub async fn pty(ws: WebSocketUpgrade, State(g): State<Shared>, Query(q): Query<PtyQuery>) -> Response {
    ws.on_upgrade(move |socket| async move {
        if let Err(e) = run_pty(socket, g, q).await {
            tracing::warn!("pty session ended: {e:#}");
        }
    })
}

async fn run_pty(socket: WebSocket, g: Shared, q: PtyQuery) -> anyhow::Result<()> {
    let pair = native_pty_system().openpty(PtySize { rows: q.rows, cols: q.cols, pixel_width: 0, pixel_height: 0 })?;
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "bash".into());
    let mut cmd = CommandBuilder::new(shell);
    cmd.cwd(&g.root);
    cmd.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let master = pair.master;

    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let (in_tx, in_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        while let Ok(data) = in_rx.recv() {
            if writer.write_all(&data).is_err() {
                break;
            }
            let _ = writer.flush();
        }
    });

    let (mut sink, mut stream) = socket.split();
    loop {
        tokio::select! {
            out = out_rx.recv() => match out {
                Some(data) => sink.send(Message::Binary(data.into())).await?,
                None => break,
            },
            msg = stream.next() => match msg {
                Some(Ok(Message::Binary(b))) => { let _ = in_tx.send(b.to_vec()); }
                Some(Ok(Message::Text(t))) => {
                    if let Ok(PtyControl::Resize { cols, rows }) = serde_json::from_str(t.as_str()) {
                        let _ = master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
                    } else {
                        let _ = in_tx.send(t.as_bytes().to_vec());
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    }
    let _ = child.kill();
    let _ = sink.send(Message::Close(None)).await;
    Ok(())
}

pub async fn vnc(ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(|socket| async move {
        if let Err(e) = run_vnc(socket).await {
            tracing::warn!("vnc bridge ended: {e:#}");
        }
    })
}

async fn run_vnc(socket: WebSocket) -> anyhow::Result<()> {
    let port: u16 = std::env::var("GX_VNC_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5900);
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| anyhow::anyhow!("no VNC server on port {port}: {e}"))?;
    let (mut rd, mut wr) = tcp.into_split();
    let (mut sink, mut stream) = socket.split();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        tokio::select! {
            n = rd.read(&mut buf) => {
                let n = n?;
                if n == 0 { break; }
                sink.send(Message::Binary(buf[..n].to_vec().into())).await?;
            }
            msg = stream.next() => match msg {
                Some(Ok(Message::Binary(b))) => wr.write_all(&b).await?,
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    }
    Ok(())
}
