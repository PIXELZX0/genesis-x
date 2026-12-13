//! Browser automation for the browser tool. Firefox (the images' browser) is driven
//! over WebDriver BiDi; Chromium, which some hosts have instead, over the Chrome
//! DevTools Protocol. Either is launched on demand inside the VM; when an X display
//! exists it runs headful so the user can watch it through the desktop (VNC) view.
use futures::{SinkExt, StreamExt};
use gx_proto::vm::{site_matches, url_host, BrowserAction, Image, VmOutput};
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

/// The passkey authenticator every top-level page gets (see passkeys.js), without its
/// leading comment so it reads as one function expression.
fn passkey_shim() -> &'static str {
    let src = include_str!("passkeys.js");
    let start = src.find("() =>").unwrap_or(0);
    src[start..].trim_end()
}

/// Profile prefs that keep a fresh Firefox from opening welcome, privacy-notice or
/// what's-new tabs and from asking to be the default browser.
const FIREFOX_PREFS: &str = r#"user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.startup.page", 0);
user_pref("startup.homepage_welcome_url", "about:blank");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("trailhead.firstrun.didSeeAboutWelcome", true);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.policy.firstRunURL", "");
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.translations.automaticallyPopup", false);
user_pref("app.update.auto", false);
"#;

#[derive(Default)]
pub struct Browser {
    session: Mutex<Option<Session>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Firefox,
    Chromium,
}

struct Session {
    _child: Option<tokio::process::Child>,
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    kind: Kind,
    /// The BiDi browsing context (tab) actions go to; unused over CDP.
    context: String,
    /// Where the mouse pointer is in the viewport, so the next move starts there.
    mouse: (f64, f64),
}

/// An element on screen: its box and the viewport's size, in CSS pixels.
struct Target {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    vw: f64,
    vh: f64,
}

fn rnd(lo: f64, hi: f64) -> f64 {
    lo + rand::random::<f64>() * (hi - lo)
}

fn start_mouse() -> (f64, f64) {
    (rnd(300.0, 900.0), rnd(200.0, 600.0))
}

/// How long each key is held and the pause after it, in ms, like a person typing:
/// uneven gaps, longer after spaces and punctuation, now and then a short stop.
/// Long texts are typed faster so the whole stays near 30 seconds at most.
fn key_timings(text: &str) -> Vec<(char, u64, u64)> {
    let chars: Vec<char> = text.chars().filter(|&c| c != '\r').collect();
    let mut out: Vec<(char, f64, f64)> = chars
        .iter()
        .map(|&c| {
            let mut gap = rnd(40.0, 150.0);
            if c == ' ' {
                gap += rnd(0.0, 80.0);
            } else if ".,!?;:".contains(c) || c == '\n' {
                gap += rnd(80.0, 250.0);
            }
            if rand::random::<f64>() < 0.03 {
                gap += rnd(250.0, 600.0);
            }
            (c, rnd(20.0, 60.0), gap)
        })
        .collect();
    let total: f64 = out.iter().map(|(_, h, g)| h + g).sum();
    let scale = (30_000.0 / total.max(1.0)).min(1.0);
    for (_, h, g) in &mut out {
        *h *= scale;
        *g *= scale;
    }
    out.into_iter().map(|(c, h, g)| (c, h.round() as u64, g.round() as u64)).collect()
}

/// A mouse path from one point to another, as (x, y, ms to get there) steps: a
/// curve rather than a straight line, slow at both ends, with a little jitter.
fn mouse_path(from: (f64, f64), to: (f64, f64)) -> Vec<(f64, f64, u64)> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 2.0 {
        return vec![(to.0, to.1, rnd(30.0, 80.0) as u64)];
    }
    // Control points pushed off the straight line, to either side.
    let (nx, ny) = (-dy / dist, dx / dist);
    let bend = |t: f64| {
        let off = rnd(-0.3, 0.3) * dist;
        (from.0 + dx * t + nx * off, from.1 + dy * t + ny * off)
    };
    let (c1, c2) = (bend(rnd(0.2, 0.4)), bend(rnd(0.6, 0.8)));
    let steps = (dist / 20.0).clamp(10.0, 40.0) as usize;
    let total = (rnd(200.0, 350.0) + dist * rnd(0.5, 0.9)).min(1500.0);
    let step_ms = (total / steps as f64).round().max(1.0) as u64;
    (1..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let t = t * t * (3.0 - 2.0 * t);
            let u = 1.0 - t;
            let x = u * u * u * from.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * to.0;
            let y = u * u * u * from.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * to.1;
            if i == steps {
                (to.0, to.1, step_ms)
            } else {
                (x + rnd(-1.0, 1.0), y + rnd(-1.0, 1.0), step_ms)
            }
        })
        .collect()
}

/// The browser to drive: Firefox first, then Chromium.
fn find_browser() -> Option<(Kind, String)> {
    let path = std::env::var_os("PATH")?;
    let names = [
        (Kind::Firefox, "firefox"),
        (Kind::Firefox, "firefox-esr"),
        (Kind::Chromium, "chromium"),
        (Kind::Chromium, "chromium-browser"),
        (Kind::Chromium, "google-chrome"),
        (Kind::Chromium, "google-chrome-stable"),
    ];
    for (kind, name) in names {
        for dir in std::env::split_paths(&path) {
            if dir.join(name).is_file() {
                return Some((kind, name.to_string()));
            }
        }
    }
    None
}

pub fn available() -> bool {
    find_browser().is_some()
}

/// Browser sandboxes need user namespaces, which containers usually lack; the VM is
/// the isolation boundary, so images opt out with GX_BROWSER_NO_SANDBOX=1.
fn no_sandbox() -> bool {
    (unsafe { libc::geteuid() }) == 0
        || std::env::var_os("GX_BROWSER_NO_SANDBOX").is_some()
        || std::env::var_os("GX_CHROMIUM_NO_SANDBOX").is_some()
}

/// The browser connection is gone (Chromium's tab closed, or the browser exited or
/// crashed): the session must be dropped and a new one started.
#[derive(Debug)]
struct Disconnected(String);

impl std::fmt::Display for Disconnected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "browser connection closed: {}", self.0)
    }
}

impl std::error::Error for Disconnected {}

/// Firefox's tab was closed while Firefox kept running: open another tab.
#[derive(Debug)]
struct TabGone;

impl std::fmt::Display for TabGone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the browser tab was closed")
    }
}

impl std::error::Error for TabGone {}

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

fn is_tab_gone(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<TabGone>())
}

fn base() -> String {
    format!("http://127.0.0.1:{DEBUG_PORT}")
}

async fn devtools_up(http: &reqwest::Client) -> bool {
    http.get(format!("{}/json/version", base())).send().await.is_ok_and(|r| r.status().is_success())
}

/// Kills the Firefox still running on this profile, which Firefox records in the
/// profile's `lock` link as `<ip>:+<pid>`, and waits for it to go.
async fn kill_profile_owner(profile: &std::path::Path) {
    let Ok(target) = std::fs::read_link(profile.join("lock")) else { return };
    let Some(pid) = target.to_string_lossy().rsplit_once('+').and_then(|(_, p)| p.parse::<libc::pid_t>().ok()) else {
        return;
    };
    if pid <= 1 || unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
        return;
    }
    for _ in 0..50 {
        if unsafe { libc::kill(pid, 0) } != 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A BiDi script result (a serialized RemoteValue) as plain JSON, as CDP's
/// returnByValue gives it.
fn remote_to_json(v: &Value) -> Value {
    let val = &v["value"];
    match v["type"].as_str().unwrap_or("") {
        "string" | "boolean" | "bigint" | "date" => val.clone(),
        // NaN, Infinity and -0 come as strings and have no JSON form.
        "number" if val.is_number() => val.clone(),
        "number" if val == "-0" => json!(0),
        "regexp" => {
            json!(format!("/{}/{}", val["pattern"].as_str().unwrap_or(""), val["flags"].as_str().unwrap_or("")))
        }
        "array" | "set" | "nodelist" | "htmlcollection" => {
            Value::Array(val.as_array().map(|a| a.iter().map(remote_to_json).collect()).unwrap_or_default())
        }
        "object" | "map" => {
            let mut m = serde_json::Map::new();
            for pair in val.as_array().into_iter().flatten() {
                let key = match &pair[0] {
                    Value::String(k) => k.clone(),
                    k => match remote_to_json(k) {
                        Value::String(k) => k,
                        k => k.to_string(),
                    },
                };
                m.insert(key, remote_to_json(&pair[1]));
            }
            Value::Object(m)
        }
        "undefined" | "null" | "number" => Value::Null,
        // Functions, nodes, windows and the like have no value to return.
        _ => json!({}),
    }
}

/// A key name as WebDriver's key value.
fn webdriver_key(key: &str) -> Option<String> {
    let k = match key {
        "Enter" | "\n" => "\u{E007}",
        "Tab" | "\t" => "\u{E004}",
        "Escape" => "\u{E00C}",
        "Backspace" => "\u{E003}",
        "ArrowLeft" => "\u{E012}",
        "ArrowUp" => "\u{E013}",
        "ArrowRight" => "\u{E014}",
        "ArrowDown" => "\u{E015}",
        k if k.chars().count() == 1 => k,
        _ => return None,
    };
    Some(k.to_string())
}

impl Session {
    async fn start() -> anyhow::Result<Self> {
        let (kind, bin) =
            find_browser().ok_or_else(|| anyhow::anyhow!("no browser found on this computer (install Firefox)"))?;
        match kind {
            Kind::Firefox => Self::start_firefox(bin).await,
            Kind::Chromium => Self::start_chromium(bin).await,
        }
    }

    async fn start_firefox(bin: String) -> anyhow::Result<Self> {
        let url = format!("ws://127.0.0.1:{DEBUG_PORT}/session");
        // A Firefox already listening: one this gx-vm started before its session was
        // dropped, or one left by an earlier gx-vm.
        if let Ok((ws, _)) = tokio_tungstenite::connect_async(url.as_str()).await {
            match Self::firefox_session(None, ws).await {
                Ok(s) => return Ok(s),
                // It allows one WebDriver session and an earlier gx-vm still holds it.
                Err(e) => tracing::warn!("cannot use the running Firefox, restarting it: {e:#}"),
            }
        }
        let profile = std::env::temp_dir().join("gx-firefox");
        std::fs::create_dir_all(&profile)?;
        kill_profile_owner(&profile).await;
        // Left by a Firefox that was killed; nothing else uses this profile.
        let _ = std::fs::remove_file(profile.join("lock"));
        let _ = std::fs::remove_file(profile.join(".parentlock"));
        std::fs::write(profile.join("user.js"), FIREFOX_PREFS)?;
        let mut cmd = tokio::process::Command::new(bin);
        cmd.arg("--remote-debugging-port")
            .arg(DEBUG_PORT.to_string())
            .arg("--profile")
            .arg(&profile)
            .args(["--no-remote", "--new-instance"]);
        if std::env::var_os("DISPLAY").is_none() {
            cmd.arg("--headless");
        } else {
            cmd.args(["--width", "1280", "--height", "800"]);
        }
        if no_sandbox() {
            for var in [
                "MOZ_DISABLE_CONTENT_SANDBOX",
                "MOZ_DISABLE_GMP_SANDBOX",
                "MOZ_DISABLE_RDD_SANDBOX",
                "MOZ_DISABLE_SOCKET_PROCESS_SANDBOX",
            ] {
                cmd.env(var, "1");
            }
        }
        cmd.arg("about:blank")
            .kill_on_drop(true)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let child = cmd.spawn()?;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Ok((ws, _)) = tokio_tungstenite::connect_async(url.as_str()).await {
                return Self::firefox_session(Some(child), ws).await;
            }
        }
        anyhow::bail!("Firefox did not open WebDriver BiDi on port {DEBUG_PORT}")
    }

    async fn firefox_session(
        child: Option<tokio::process::Child>,
        ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    ) -> anyhow::Result<Self> {
        let mut s =
            Self { _child: child, ws, next_id: 1, kind: Kind::Firefox, context: String::new(), mouse: start_mouse() };
        s.call("session.new", json!({ "capabilities": {} })).await?;
        if let Err(e) = s.call("script.addPreloadScript", json!({ "functionDeclaration": passkey_shim() })).await {
            tracing::warn!("cannot install the passkey script: {e:#}");
        }
        s.context = s.open_tab().await?;
        Ok(s)
    }

    /// Firefox's first tab, or a new one when it has none.
    async fn open_tab(&mut self) -> anyhow::Result<String> {
        let tree = self.call("browsingContext.getTree", json!({ "maxDepth": 0 })).await?;
        let context = match tree["contexts"].as_array().and_then(|c| c.first()).and_then(|c| c["context"].as_str()) {
            Some(c) => c.to_string(),
            None => {
                let r = self.call("browsingContext.create", json!({ "type": "tab" })).await?;
                r["context"].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("cannot open a browser tab"))?
            }
        };
        // Headless Firefox ignores --window-size here, so the page gets the size
        // Chromium's window had; with a display, the window size sets it.
        if std::env::var_os("DISPLAY").is_none() {
            let viewport = json!({ "context": context, "viewport": { "width": 1280, "height": 800 } });
            self.call("browsingContext.setViewport", viewport).await?;
        }
        Ok(context)
    }

    async fn start_chromium(bin: String) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).build()?;
        let mut child = None;
        if !devtools_up(&http).await {
            let mut cmd = tokio::process::Command::new(bin);
            cmd.args([
                &format!("--remote-debugging-port={DEBUG_PORT}"),
                "--user-data-dir=/tmp/gx-chromium",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-dev-shm-usage",
                "--window-size=1280,800",
            ]);
            if no_sandbox() {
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
        let mut s =
            Self { _child: child, ws, next_id: 1, kind: Kind::Chromium, context: String::new(), mouse: start_mouse() };
        // Chromium runs scripts on new documents only for sessions with Page enabled.
        let source = format!("({})();", passkey_shim());
        let installed = match s.call("Page.enable", json!({})).await {
            Ok(_) => s.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source })).await,
            Err(e) => Err(e),
        };
        if let Err(e) = installed {
            tracing::warn!("cannot install the passkey script: {e:#}");
        }
        Ok(s)
    }

    /// One command, CDP or BiDi: both send {id, method, params} and answer with the id.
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
                    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
                        // BiDi: {"error": "no such frame", "message": ...}; CDP: {"error": {"message": ...}}.
                        if err == "no such frame" {
                            return Err(TabGone.into());
                        }
                        let msg = v["message"]
                            .as_str()
                            .or(err["message"].as_str())
                            .or(err.as_str())
                            .unwrap_or("browser error");
                        anyhow::bail!("{method}: {msg}");
                    }
                    return Ok(v["result"].clone());
                }
            }
            Err(Disconnected("the tab went away".into()).into())
        };
        tokio::time::timeout(Duration::from_secs(60), fut).await.map_err(|_| anyhow::anyhow!("{method} timed out"))?
    }

    async fn eval(&mut self, expr: &str) -> anyhow::Result<Value> {
        if self.kind == Kind::Firefox {
            let params = json!({
                "expression": expr,
                "target": { "context": self.context },
                "awaitPromise": true,
                "resultOwnership": "none",
                "serializationOptions": { "maxObjectDepth": 20 },
            });
            let r = self.call("script.evaluate", params).await?;
            if r["type"] == "exception" {
                let ex = &r["exceptionDetails"];
                let msg = ex["text"].as_str().unwrap_or("exception");
                anyhow::bail!("JavaScript error: {msg}");
            }
            return Ok(remote_to_json(&r["result"]));
        }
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
                Err(e) if is_disconnect(&e) || is_tab_gone(&e) => return,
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

    async fn navigate(&mut self, url: &str) -> anyhow::Result<()> {
        if self.kind == Kind::Firefox {
            let params = json!({ "context": self.context, "url": url, "wait": "interactive" });
            return match self.call("browsingContext.navigate", params).await {
                Err(e) if !is_disconnect(&e) && !is_tab_gone(&e) => {
                    let msg = e.to_string();
                    anyhow::bail!(
                        "navigation failed: {}",
                        msg.strip_prefix("browsingContext.navigate: ").unwrap_or(&msg)
                    )
                }
                r => r.map(drop),
            };
        }
        let r = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(err) = r["errorText"].as_str() {
            anyhow::bail!("navigation failed: {err}");
        }
        Ok(())
    }

    /// Types text into the focused element one key at a time, at a person's pace.
    async fn insert_text(&mut self, text: &str) -> anyhow::Result<()> {
        let keys = key_timings(text);
        if self.kind == Kind::Firefox {
            // In chunks, so no one command runs long.
            for chunk in keys.chunks(40) {
                let mut actions = Vec::new();
                for &(c, hold, gap) in chunk {
                    let k = webdriver_key(&c.to_string()).unwrap_or_default();
                    actions.push(json!({ "type": "keyDown", "value": k }));
                    actions.push(json!({ "type": "pause", "duration": hold }));
                    actions.push(json!({ "type": "keyUp", "value": k }));
                    actions.push(json!({ "type": "pause", "duration": gap }));
                }
                self.perform_keys(actions).await?;
            }
            return Ok(());
        }
        for (c, hold, gap) in keys {
            let (down, up) = match c {
                '\n' => key_params("Enter"),
                '\t' => key_params("Tab"),
                c => {
                    let c = c.to_string();
                    (
                        json!({ "type": "keyDown", "key": c, "text": c, "unmodifiedText": c }),
                        json!({ "type": "keyUp", "key": c }),
                    )
                }
            };
            self.call("Input.dispatchKeyEvent", down).await?;
            tokio::time::sleep(Duration::from_millis(hold)).await;
            self.call("Input.dispatchKeyEvent", up).await?;
            tokio::time::sleep(Duration::from_millis(gap)).await;
        }
        Ok(())
    }

    /// Scrolls the element into view and returns where it is, or None if nothing matches.
    async fn locate(&mut self, sel_js: &str) -> anyhow::Result<Option<Target>> {
        let js = format!(
            "(() => {{ const el = document.querySelector({sel_js}); if (!el) return null; \
             el.scrollIntoView({{block:'center', inline:'center', behavior:'instant'}}); \
             const r = el.getBoundingClientRect(); return [r.left, r.top, r.width, r.height, innerWidth, innerHeight]; }})()"
        );
        let v = self.eval(&js).await?;
        let Some(a) = v.as_array() else { return Ok(None) };
        let n = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Ok(Some(Target { left: n(0), top: n(1), width: n(2), height: n(3), vw: n(4), vh: n(5) }))
    }

    /// A point inside the element that a click there would reach, or None when the
    /// element has no size or something covers it.
    async fn click_point(&mut self, sel_js: &str, t: &Target) -> anyhow::Result<Option<(f64, f64)>> {
        if t.width < 1.0 || t.height < 1.0 {
            return Ok(None);
        }
        let x = (t.left + t.width * rnd(0.3, 0.7)).clamp(1.0, (t.vw - 2.0).max(1.0)).round();
        let y = (t.top + t.height * rnd(0.3, 0.7)).clamp(1.0, (t.vh - 2.0).max(1.0)).round();
        let js = format!(
            "(() => {{ const el = document.querySelector({sel_js}); const hit = document.elementFromPoint({x}, {y}); \
             return !!(el && hit && (el === hit || el.contains(hit))); }})()"
        );
        Ok((self.eval(&js).await? == true).then_some((x, y)))
    }

    /// Moves the mouse there along a curve and clicks with the left button, as a
    /// person would; the page gets real (trusted) mouse events.
    async fn human_click(&mut self, x: f64, y: f64) -> anyhow::Result<()> {
        let path = mouse_path(self.mouse, (x, y));
        let (aim, press) = (rnd(60.0, 180.0) as u64, rnd(50.0, 130.0) as u64);
        if self.kind == Kind::Firefox {
            let mut actions: Vec<Value> = path
                .iter()
                .map(|&(px, py, ms)| {
                    json!({ "type": "pointerMove", "x": px.round() as i64, "y": py.round() as i64, "duration": ms, "origin": "viewport" })
                })
                .collect();
            actions.push(json!({ "type": "pause", "duration": aim }));
            actions.push(json!({ "type": "pointerDown", "button": 0 }));
            actions.push(json!({ "type": "pause", "duration": press }));
            actions.push(json!({ "type": "pointerUp", "button": 0 }));
            let params = json!({
                "context": self.context,
                "actions": [{ "type": "pointer", "id": "gx-mouse", "parameters": { "pointerType": "mouse" }, "actions": actions }],
            });
            self.call("input.performActions", params).await?;
        } else {
            for (px, py, ms) in path {
                self.call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": px, "y": py })).await?;
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            tokio::time::sleep(Duration::from_millis(aim)).await;
            let at = |kind: &str| json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 });
            self.call("Input.dispatchMouseEvent", at("mousePressed")).await?;
            tokio::time::sleep(Duration::from_millis(press)).await;
            self.call("Input.dispatchMouseEvent", at("mouseReleased")).await?;
        }
        self.mouse = (x, y);
        Ok(())
    }

    async fn press(&mut self, key: &str) -> anyhow::Result<()> {
        if self.kind == Kind::Firefox {
            let k = webdriver_key(key).ok_or_else(|| anyhow::anyhow!("unsupported key {key:?}"))?;
            return self
                .perform_keys(vec![json!({ "type": "keyDown", "value": k }), json!({ "type": "keyUp", "value": k })])
                .await;
        }
        let (down, up) = key_params(key);
        self.call("Input.dispatchKeyEvent", down).await?;
        self.call("Input.dispatchKeyEvent", up).await?;
        Ok(())
    }

    async fn perform_keys(&mut self, actions: Vec<Value>) -> anyhow::Result<()> {
        let params = json!({
            "context": self.context,
            "actions": [{ "type": "key", "id": "gx-keyboard", "actions": actions }],
        });
        self.call("input.performActions", params).await.map(drop)
    }

    async fn screenshot(&mut self) -> anyhow::Result<String> {
        let r = if self.kind == Kind::Firefox {
            self.call("browsingContext.captureScreenshot", json!({ "context": self.context })).await?
        } else {
            self.call("Page.captureScreenshot", json!({ "format": "png" })).await?
        };
        Ok(r["data"].as_str().ok_or_else(|| anyhow::anyhow!("no screenshot data"))?.to_string())
    }

    /// The top-level page's URL as the browser reports it, which page scripts cannot
    /// change.
    async fn top_url(&mut self) -> anyhow::Result<String> {
        if self.kind == Kind::Firefox {
            let tree = self.call("browsingContext.getTree", json!({ "root": self.context, "maxDepth": 0 })).await?;
            let url = tree["contexts"].get(0).and_then(|c| c["url"].as_str());
            return Ok(url.unwrap_or("").to_string());
        }
        let h = self.call("Page.getNavigationHistory", json!({})).await?;
        let i = h["currentIndex"].as_u64().unwrap_or(0) as usize;
        Ok(h["entries"].get(i).and_then(|e| e["url"].as_str()).unwrap_or("").to_string())
    }

    /// The WebAuthn request the page waits on, if any; `None` also when the page has
    /// no passkey script (it was loaded before the browser got one).
    async fn passkey_pending(&mut self) -> anyhow::Result<Option<Value>> {
        let v = self.eval("window.__gxPasskeys ? window.__gxPasskeys.pending() : null").await?;
        Ok(v.as_str().and_then(|s| serde_json::from_str(s).ok()))
    }

    /// Clicks into a field as a person would, unless it already has focus, and leaves
    /// the caret at the end of what is there. Refuses fields in frames.
    async fn focus_field(&mut self, selector: &str) -> anyhow::Result<()> {
        let sel = serde_json::to_string(selector)?;
        let target = self.locate(&sel).await?.ok_or_else(|| anyhow::anyhow!("no element matches {selector:?}"))?;
        let focused = self.eval(&format!("document.querySelector({sel}).contains(document.activeElement)")).await?;
        if focused != true {
            if let Some((x, y)) = self.click_point(&sel, &target).await? {
                self.human_click(x, y).await?;
                tokio::time::sleep(Duration::from_millis(rnd(150.0, 400.0) as u64)).await;
            }
        }
        let js = format!(
            "(() => {{ const el = document.querySelector({sel}); if (!el) return 'not found'; \
             if (!el.contains(document.activeElement)) el.focus(); const a = document.activeElement; \
             if (!a || a.tagName === 'IFRAME' || a.tagName === 'FRAME') return 'frame'; \
             if (typeof a.value === 'string') {{ try {{ a.setSelectionRange(a.value.length, a.value.length); }} catch (e) {{}} }} \
             return 'ok'; }})()"
        );
        match self.eval(&js).await?.as_str() {
            Some("ok") => Ok(()),
            Some("frame") => {
                anyhow::bail!("{selector:?} is in a frame; only fields of the page itself can be typed into")
            }
            _ => anyhow::bail!("no element matches {selector:?}"),
        }
    }

    async fn back(&mut self) -> anyhow::Result<()> {
        if self.kind == Kind::Firefox {
            let params = json!({ "context": self.context, "delta": -1 });
            return self.call("browsingContext.traverseHistory", params).await.map(drop);
        }
        self.eval("history.back()").await.map(drop)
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
                // The cached connection died since the last call (tab closed, the
                // browser restarted): drop it and run the action once more on a fresh one.
                Err(e) if is_disconnect(&e) => {
                    *guard = None;
                    if retried {
                        return Err(e);
                    }
                    retried = true;
                }
                // Firefox is still up but its tab was closed: use another tab.
                Err(e) if is_tab_gone(&e) && !retried => {
                    retried = true;
                    s.context = s.open_tab().await?;
                }
                res => return res,
            }
        }
    }

    async fn act(s: &mut Session, action: BrowserAction) -> anyhow::Result<VmOutput> {
        let sel_js = |sel: &str| serde_json::to_string(sel).unwrap_or_default();
        match action {
            BrowserAction::Navigate { url } => {
                s.navigate(&url).await?;
                s.wait_ready().await;
                let out = VmOutput::text(s.summary().await?);
                Ok(with_passkey_request(s, out).await)
            }
            BrowserAction::Click { selector } => {
                let sel = sel_js(&selector);
                let target = s.locate(&sel).await?.ok_or_else(|| anyhow::anyhow!("no element matches {selector:?}"))?;
                match s.click_point(&sel, &target).await? {
                    Some((x, y)) => s.human_click(x, y).await?,
                    // Hidden or covered: a mouse cannot reach it, so click it from script.
                    None => {
                        s.eval(&format!("document.querySelector({sel}).click()")).await?;
                    }
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.wait_ready().await;
                let out = VmOutput::text(format!("clicked {selector}\n{}", s.summary().await?));
                Ok(with_passkey_request(s, out).await)
            }
            BrowserAction::Type { selector, text } => {
                s.focus_field(&selector).await?;
                s.insert_text(&text).await?;
                Ok(VmOutput::text(format!("typed {} characters into {selector}", text.chars().count())))
            }
            BrowserAction::Press { key } => {
                s.press(&key).await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                Ok(with_passkey_request(s, VmOutput::text(format!("pressed {key}"))).await)
            }
            BrowserAction::Screenshot => {
                let data = s.screenshot().await?;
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
                s.back().await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.wait_ready().await;
                let out = VmOutput::text(s.summary().await?);
                Ok(with_passkey_request(s, out).await)
            }
            BrowserAction::Fill { selector, text, sites } => {
                let url = s.top_url().await?;
                check_site(&url, &sites)?;
                s.focus_field(&selector).await?;
                s.insert_text(&text).await?;
                // A page that navigated away while the text was typed got part of it.
                let after = s.top_url().await?;
                if url_host(&after) != url_host(&url) {
                    anyhow::bail!("the page left {} while the secret was typed", url_host(&url).unwrap_or_default());
                }
                Ok(VmOutput::text(format!("filled {selector}")))
            }
            BrowserAction::PasskeyRequest { wait_ms } => {
                let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms.unwrap_or(0).min(30_000));
                let request = loop {
                    let r = s.passkey_pending().await?;
                    if r.is_some() || tokio::time::Instant::now() >= deadline {
                        break r;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                };
                let script = s.eval("!!window.__gxPasskeys").await? == true;
                let url = s.top_url().await?;
                Ok(VmOutput {
                    text: String::new(),
                    data: Some(json!({ "url": url, "request": request, "script": script })),
                    ..Default::default()
                })
            }
            BrowserAction::PasskeyRespond { response, error } => {
                let js = match (response, error) {
                    (Some(r), _) => format!("window.__gxPasskeys ? window.__gxPasskeys.respond({r}) : 'none'"),
                    (None, e) => format!(
                        "window.__gxPasskeys ? window.__gxPasskeys.fail({}) : 'none'",
                        serde_json::to_string(e.as_deref().unwrap_or("NotAllowedError"))?
                    ),
                };
                if s.eval(&js).await? != "ok" {
                    anyhow::bail!("the page is no longer waiting for a passkey");
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                s.wait_ready().await;
                Ok(VmOutput::text(s.summary().await?))
            }
        }
    }
}

/// Refuses a page that is not on one of the sites (none means any page).
fn check_site(url: &str, sites: &[String]) -> anyhow::Result<()> {
    if sites.is_empty() {
        return Ok(());
    }
    let host = url_host(url).ok_or_else(|| anyhow::anyhow!("the browser is not on a website ({url})"))?;
    if sites.iter().any(|site| site_matches(&host, site)) {
        Ok(())
    } else {
        anyhow::bail!("the page is on {host}, which is not a site of this credential ({})", sites.join(", "))
    }
}

/// Notes in the output's data when the page now waits on a passkey request, so the
/// control plane can tell the agent.
async fn with_passkey_request(s: &mut Session, mut out: VmOutput) -> VmOutput {
    if let Ok(Some(req)) = s.passkey_pending().await {
        out.data = Some(json!({ "passkey_request": req }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_path_ends_on_target() {
        for _ in 0..100 {
            let to = (rnd(0.0, 1280.0), rnd(0.0, 800.0));
            let path = mouse_path((rnd(0.0, 1280.0), rnd(0.0, 800.0)), to);
            let last = path.last().unwrap();
            assert_eq!((last.0, last.1), to);
            assert!(path.len() <= 40);
            assert!(path.iter().map(|p| p.2).sum::<u64>() <= 1600);
        }
    }

    #[test]
    fn long_text_is_typed_faster() {
        let short: u64 = key_timings("hello").iter().map(|k| k.1 + k.2).sum();
        assert!(short >= 5 * 60);
        let long: u64 = key_timings(&"a".repeat(5000)).iter().map(|k| k.1 + k.2).sum();
        assert!(long <= 31_000, "{long}");
        assert_eq!(key_timings("a\r\nb").iter().map(|k| k.0).collect::<String>(), "a\nb");
    }
}
