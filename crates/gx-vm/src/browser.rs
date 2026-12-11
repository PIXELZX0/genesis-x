//! Browser automation through a small Chrome DevTools Protocol client.
//! Chromium is launched on demand inside the VM; when an X display exists it runs
//! headful so the user can watch it through the desktop (VNC) view.
use futures::{SinkExt, StreamExt};
use gx_proto::vm::{BrowserAction, Image, VmOutput};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_tungstenite::{
    tungstenite::{self, Message},
    MaybeTlsStream, WebSocketStream,
};

const DEBUG_PORT: u16 = 9222;
const MAX_TEXT: usize = 20_000;

#[derive(Default)]
pub struct Browser {
    session: Mutex<Option<Session>>,
}

struct Session {
    _child: Option<tokio::process::Child>,
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
}

pub fn find_chromium() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for name in ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable"] {
        for dir in std::env::split_paths(&path) {
            if dir.join(name).is_file() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// The DevTools websocket is gone (tab closed, Chromium exited or crashed): the
/// session must be dropped and a new one started.
#[derive(Debug)]
struct Disconnected(String);

impl std::fmt::Display for Disconnected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "browser connection closed: {}", self.0)
    }
}

impl std::error::Error for Disconnected {}

fn ws_err(e: tungstenite::Error) -> anyhow::Error {
    use tungstenite::Error as E;
    match e {
        E::ConnectionClosed | E::AlreadyClosed | E::Io(_) | E::Protocol(_) => Disconnected(e.to_string()).into(),
        e => e.into(),
    }
}

fn is_disconnect(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Disconnected>())
}

fn base() -> String {
    format!("http://127.0.0.1:{DEBUG_PORT}")
}

async fn devtools_up(http: &reqwest::Client) -> bool {
    http.get(format!("{}/json/version", base())).send().await.is_ok_and(|r| r.status().is_success())
}

impl Session {
    async fn start() -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).build()?;
        let mut child = None;
        if !devtools_up(&http).await {
            let bin = find_chromium().ok_or_else(|| anyhow::anyhow!("no Chromium found on this computer"))?;
            let mut cmd = tokio::process::Command::new(bin);
            cmd.args([
                &format!("--remote-debugging-port={DEBUG_PORT}"),
                "--user-data-dir=/tmp/gx-chromium",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-dev-shm-usage",
                "--window-size=1280,800",
            ]);
            // Chromium's own sandbox needs user namespaces, which containers usually lack;
            // the VM is the isolation boundary, so images opt out with GX_CHROMIUM_NO_SANDBOX=1.
            if unsafe { libc::geteuid() } == 0 || std::env::var_os("GX_CHROMIUM_NO_SANDBOX").is_some() {
                cmd.arg("--no-sandbox");
            }
            if std::env::var_os("DISPLAY").is_none() {
                cmd.arg("--headless=new");
            }
            cmd.arg("about:blank")
                .kill_on_drop(true)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            child = Some(cmd.spawn()?);
            let mut ok = false;
            for _ in 0..50 {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if devtools_up(&http).await {
                    ok = true;
                    break;
                }
            }
            if !ok {
                anyhow::bail!("Chromium did not expose DevTools on port {DEBUG_PORT}");
            }
        }
        let targets: Vec<Value> = http.get(format!("{}/json/list", base())).send().await?.json().await?;
        let ws_url = match targets.iter().find(|t| t["type"] == "page").and_then(|t| t["webSocketDebuggerUrl"].as_str())
        {
            Some(u) => u.to_string(),
            None => {
                let t: Value = http.put(format!("{}/json/new?about:blank", base())).send().await?.json().await?;
                t["webSocketDebuggerUrl"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("cannot open a browser tab"))?
                    .to_string()
            }
        };
        let (ws, _) = tokio_tungstenite::connect_async(ws_url.as_str()).await?;
        Ok(Self { _child: child, ws, next_id: 1 })
    }

    async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.ws
            .send(Message::text(json!({ "id": id, "method": method, "params": params }).to_string()))
            .await
            .map_err(ws_err)?;
        let fut = async {
            while let Some(msg) = self.ws.next().await {
                let Message::Text(t) = msg.map_err(ws_err)? else { continue };
                let v: Value = serde_json::from_str(&t)?;
                if v["id"].as_u64() == Some(id) {
                    if let Some(err) = v.get("error") {
                        anyhow::bail!("{method}: {}", err["message"].as_str().unwrap_or("CDP error"));
                    }
                    return Ok(v["result"].clone());
                }
            }
            Err(Disconnected("the tab went away".into()).into())
        };
        tokio::time::timeout(Duration::from_secs(60), fut).await.map_err(|_| anyhow::anyhow!("{method} timed out"))?
    }

    async fn eval(&mut self, expr: &str) -> anyhow::Result<Value> {
        let r = self
            .call("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true, "awaitPromise": true }))
            .await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let msg = ex["exception"]["description"].as_str().or(ex["text"].as_str()).unwrap_or("exception");
            anyhow::bail!("JavaScript error: {msg}");
        }
        Ok(r["result"]["value"].clone())
    }

    async fn wait_ready(&mut self) {
        for _ in 0..60 {
            match self.eval("document.readyState").await {
                Ok(v) if v == "complete" => return,
                Err(e) if is_disconnect(&e) => return,
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn summary(&mut self) -> anyhow::Result<String> {
        let v = self.eval("JSON.stringify({title: document.title, url: location.href})").await?;
        let v: Value = serde_json::from_str(v.as_str().unwrap_or("{}"))?;
        Ok(format!("title: {}\nurl: {}", v["title"].as_str().unwrap_or(""), v["url"].as_str().unwrap_or("")))
    }
}

fn clip(s: &str) -> String {
    if s.len() <= MAX_TEXT {
        return s.to_string();
    }
    let mut end = MAX_TEXT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… [{} bytes truncated]", &s[..end], s.len() - end)
}

fn key_params(key: &str) -> (Value, Value) {
    let (code, text) = match key {
        "Enter" => (13, "\r"),
        "Tab" => (9, "\t"),
        "Escape" => (27, ""),
        "Backspace" => (8, ""),
        "ArrowUp" => (38, ""),
        "ArrowDown" => (40, ""),
        "ArrowLeft" => (37, ""),
        "ArrowRight" => (39, ""),
        _ => (0, ""),
    };
    let down = json!({ "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "windowsVirtualKeyCode": code, "text": text });
    let up = json!({ "type": "keyUp", "key": key, "windowsVirtualKeyCode": code });
    (down, up)
}

impl Browser {
    pub async fn run(&self, action: BrowserAction) -> anyhow::Result<VmOutput> {
        let mut guard = self.session.lock().await;
        let mut retried = false;
        loop {
            if guard.is_none() {
                *guard = Some(Session::start().await?);
            }
            let s = guard.as_mut().expect("session");
            match Self::act(s, action.clone()).await {
                // The cached connection died since the last call (tab closed, Chromium
                // restarted): drop it and run the action once more on a fresh one.
                Err(e) if is_disconnect(&e) => {
                    *guard = None;
                    if retried {
                        return Err(e);
                    }
                    retried = true;
                }
                res => return res,
            }
        }
    }

    async fn act(s: &mut Session, action: BrowserAction) -> anyhow::Result<VmOutput> {
        let sel_js = |sel: &str| serde_json::to_string(sel).unwrap_or_default();
        match action {
            BrowserAction::Navigate { url } => {
                let r = s.call("Page.navigate", json!({ "url": url })).await?;
                if let Some(err) = r["errorText"].as_str() {
                    anyhow::bail!("navigation failed: {err}");
                }
                s.wait_ready().await;
                Ok(VmOutput::text(s.summary().await?))
            }
            BrowserAction::Click { selector } => {
                let js = format!(
                    "(() => {{ const el = document.querySelector({}); if (!el) return 'not found'; el.scrollIntoView({{block:'center'}}); el.click(); return 'ok'; }})()",
                    sel_js(&selector)
                );
                if s.eval(&js).await? != "ok" {
                    anyhow::bail!("no element matches {selector:?}");
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.wait_ready().await;
                Ok(VmOutput::text(format!("clicked {selector}\n{}", s.summary().await?)))
            }
            BrowserAction::Type { selector, text } => {
                let js = format!(
                    "(() => {{ const el = document.querySelector({}); if (!el) return 'not found'; el.focus(); return 'ok'; }})()",
                    sel_js(&selector)
                );
                if s.eval(&js).await? != "ok" {
                    anyhow::bail!("no element matches {selector:?}");
                }
                s.call("Input.insertText", json!({ "text": text })).await?;
                Ok(VmOutput::text(format!("typed {} characters into {selector}", text.chars().count())))
            }
            BrowserAction::Press { key } => {
                let (down, up) = key_params(&key);
                s.call("Input.dispatchKeyEvent", down).await?;
                s.call("Input.dispatchKeyEvent", up).await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                Ok(VmOutput::text(format!("pressed {key}")))
            }
            BrowserAction::Screenshot => {
                let r = s.call("Page.captureScreenshot", json!({ "format": "png" })).await?;
                let data = r["data"].as_str().ok_or_else(|| anyhow::anyhow!("no screenshot data"))?.to_string();
                Ok(VmOutput {
                    text: s.summary().await?,
                    images: vec![Image { media_type: "image/png".into(), data }],
                    ..Default::default()
                })
            }
            BrowserAction::GetText { selector } => {
                let js = match &selector {
                    Some(sel) => format!("(document.querySelector({})||{{}}).innerText ?? null", sel_js(sel)),
                    None => "document.body ? document.body.innerText : ''".into(),
                };
                let v = s.eval(&js).await?;
                let text = v.as_str().ok_or_else(|| anyhow::anyhow!("no element matches {:?}", selector))?;
                Ok(VmOutput::text(clip(text)))
            }
            BrowserAction::Eval { script } => {
                let v = s.eval(&script).await?;
                Ok(VmOutput::text(clip(&serde_json::to_string_pretty(&v)?)))
            }
            BrowserAction::Back => {
                s.eval("history.back()").await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.wait_ready().await;
                Ok(VmOutput::text(s.summary().await?))
            }
        }
    }
}
