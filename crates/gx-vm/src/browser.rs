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

/// What pages get before their own scripts, as one function expression: stealth.js
/// (navigator.webdriver false, replacements that print as native code), then the
/// passkey authenticator (passkeys.js), each without its leading comment. With
/// `top_only` (Chromium) the authenticator stays out of frames.
fn preload(top_only: bool) -> String {
    let body = |src: &'static str, start: &str| src[src.find(start).unwrap_or(0)..].trim_end();
    let stealth = body(include_str!("stealth.js"), "() => {");
    let passkeys = body(include_str!("passkeys.js"), "(topOnly, hide");
    format!("() => {{ let hide; try {{ hide = ({stealth})(); }} catch (e) {{}} ({passkeys})({top_only}, hide); }}")
}

/// Profile prefs that keep a fresh Firefox from opening welcome, privacy-notice or
/// what's-new tabs and from asking to be the default browser.
///
/// The remote agent would also set the prefs it recommends for test runs, which pages
/// can notice (popups open without a click, focus test mode) and which turn off Safe
/// Browsing; it keeps Firefox's own instead. Crashes never lead to the safe-mode dialog.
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
user_pref("remote.prefs.recommended", false);
user_pref("toolkit.startup.max_resumed_crashes", -1);
"#;

/// The X display a browser gets on a computer without one (the server images): with a
/// window on a virtual screen it has WebGL and a real screen size, where a headless one
/// is easy for sites to tell from a person's. gx-vm starts its own Xvfb on the first
/// free display from :99 (never one another program serves) and keeps it while it runs.
const VIRTUAL_SCREEN: &str = "1920x1080x24";
static XVFB: Mutex<Option<(String, tokio::process::Child)>> = Mutex::const_new(None);

/// The display for the browser: the computer's own (DISPLAY), else a virtual one when
/// Xvfb is installed; `None` runs it headless.
async fn browser_display() -> Option<String> {
    if let Some(d) = std::env::var("DISPLAY").ok().filter(|d| !d.is_empty()) {
        return Some(d);
    }
    let xvfb = on_path("Xvfb")?;
    let mut held = XVFB.lock().await;
    if let Some((d, c)) = held.as_mut() {
        if matches!(c.try_wait(), Ok(None)) {
            return Some(d.clone());
        }
    }
    let name = (99..200).map(|n| format!(":{n}")).find(|d| !x_server_up(d) && !x_lock_held(d))?;
    let child = tokio::process::Command::new(xvfb)
        .args([name.as_str(), "-screen", "0", VIRTUAL_SCREEN, "-nolisten", "tcp"])
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("cannot start Xvfb, the browser runs headless: {e}");
            return None;
        }
    };
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if x_server_up(&name) {
            *held = Some((name.clone(), child));
            return Some(name);
        }
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
    }
    tracing::warn!("Xvfb did not open name {name}, the browser runs headless");
    None
}

/// Whether another X server holds `display`'s lock file, with a process still alive.
fn x_lock_held(display: &str) -> bool {
    let lock = format!("/tmp/.X{}-lock", display.trim_start_matches(':'));
    let Ok(pid) = std::fs::read_to_string(lock) else { return false };
    pid.trim().parse::<i32>().is_ok_and(|p| p > 0 && unsafe { libc::kill(p, 0) } == 0)
}

/// Whether an X server listens for `display` (":99"): on its socket in /tmp/.X11-unix,
/// or on Linux's abstract one, the only one an Xvfb that is not root opens when that
/// directory is missing.
fn x_server_up(display: &str) -> bool {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};
    let path = format!("/tmp/.X11-unix/X{}", display.trim_start_matches(':'));
    UnixStream::connect(&path).is_ok()
        || SocketAddr::from_abstract_name(path.as_bytes()).and_then(|a| UnixStream::connect_addr(&a)).is_ok()
}

/// A program's path, found on PATH.
fn on_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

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
    /// No display: the page size is set on the tab, not by the window.
    headless: bool,
}

/// One step from a document into one of its iframes.
#[derive(Clone)]
struct Hop {
    /// The browsing context the iframe element is in.
    parent: String,
    /// The iframe element's selector there, as a JSON string.
    selector: String,
    /// The iframe's own browsing context.
    context: String,
}

/// Where an action runs: the page itself (no hops), or a frame reached through them.
#[derive(Clone, Default)]
struct Frame {
    hops: Vec<Hop>,
}

/// Most frames a passkey request is looked for in.
const MAX_FRAMES: usize = 40;

/// Finds an iframe and gives its window (serialized by BiDi as its browsing context).
const IFRAME_JS: &str = "(sel) => { const el = document.querySelector(sel); if (!el) return 'none'; \
     if (el.tagName !== 'IFRAME' && el.tagName !== 'FRAME') return 'not a frame'; return el.contentWindow || 'empty'; }";

/// Where an iframe's content box starts in its document's viewport.
const IFRAME_ORIGIN_JS: &str = "(sel) => { const el = document.querySelector(sel); if (!el) return null; \
     const r = el.getBoundingClientRect(), s = getComputedStyle(el); \
     return [r.left + el.clientLeft + parseFloat(s.paddingLeft || 0), r.top + el.clientTop + parseFloat(s.paddingTop || 0)]; }";

/// The page's visible frames: a selector for each, its window, and its size.
const FRAMES_JS: &str = r#"(() => {
  const path = (el) => {
    if (el.id && document.querySelectorAll('#' + CSS.escape(el.id)).length === 1) return '#' + CSS.escape(el.id);
    const tag = el.tagName.toLowerCase();
    for (const a of ['name', 'title']) {
      const v = el.getAttribute(a);
      if (!v) continue;
      const s = tag + '[' + a + '="' + v.replace(/["\\]/g, '\\$&') + '"]';
      if (document.querySelectorAll(s).length === 1) return s;
    }
    const parts = [];
    for (let e = el; e && e !== document.documentElement; e = e.parentElement) {
      if (e !== el && e.id && document.querySelectorAll('#' + CSS.escape(e.id)).length === 1) {
        parts.unshift('#' + CSS.escape(e.id));
        break;
      }
      let i = 1;
      for (let p = e.previousElementSibling; p; p = p.previousElementSibling) if (p.tagName === e.tagName) i++;
      parts.unshift(e.tagName.toLowerCase() + ':nth-of-type(' + i + ')');
    }
    return parts.join(' > ');
  };
  return Array.from(document.querySelectorAll('iframe, frame'))
    .filter((el) => {
      const r = el.getBoundingClientRect(), s = getComputedStyle(el);
      return r.width >= 20 && r.height >= 20 && s.visibility !== 'hidden' && s.display !== 'none';
    })
    .slice(0, 8)
    .map((el) => [path(el), el.contentWindow]);
})()"#;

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

/// A standard normal sample (Box–Muller).
fn gauss() -> f64 {
    let u1 = rand::random::<f64>().max(1e-12);
    let u2 = rand::random::<f64>();
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}

/// A duration in ms the way people's are spread: log-normal around the median,
/// mostly close to it with a long tail of slow ones, clamped to [lo, hi]. A uniform
/// range has flat edges and no tail, which timing classifiers pick out.
fn human_ms(median: f64, sigma: f64, lo: f64, hi: f64) -> f64 {
    (median * (sigma * gauss()).exp()).clamp(lo, hi)
}

fn start_mouse() -> (f64, f64) {
    (rnd(300.0, 900.0), rnd(200.0, 600.0))
}

/// One step of typing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyEvent {
    Down(char),
    Up(char),
    ShiftDown,
    ShiftUp,
}

/// Characters typed with Shift held on a US layout.
fn needs_shift(c: char) -> bool {
    c.is_ascii_uppercase() || "~!@#$%^&*()_+{}|:\"<>?".contains(c)
}

/// The key events that type the text, each with when it happens in ms from the
/// start, like a person typing: uneven log-normal gaps that depend on the keys
/// around them (longer at word starts, after punctuation, for digits and symbols;
/// shorter for a repeated key), now and then a pause to think, keys that overlap
/// (the next one goes down before the last comes up), and Shift held around
/// capitals and symbols. The pace differs from call to call. Long texts are typed
/// faster so the whole stays near 30 seconds at most.
fn key_timeline(text: &str) -> Vec<(u64, KeyEvent)> {
    let chars: Vec<char> = text.chars().filter(|&c| c != '\r').collect();
    let pace = human_ms(1.0, 0.15, 0.7, 1.5);
    let mut ev: Vec<(f64, KeyEvent)> = Vec::with_capacity(chars.len() * 2 + 4);
    // When the last key went down, and when every key pressed so far is up again.
    let (mut last_down, mut all_up) = (0.0f64, 0.0f64);
    let mut shift = false;
    let mut prev: Option<char> = None;
    // When each key last came up: a key cannot go down again while still held.
    let mut key_up: std::collections::HashMap<char, f64> = std::collections::HashMap::new();
    for &c in &chars {
        let shifted = needs_shift(c);
        let mut down = match prev {
            None => human_ms(60.0, 0.5, 15.0, 300.0),
            Some(p) => {
                let mut gap = human_ms(150.0 * pace, 0.35, 50.0, 900.0);
                if p == c {
                    gap *= 0.8;
                }
                if p == ' ' {
                    gap *= 1.2;
                }
                if ".,!?;:\n".contains(p) {
                    gap += human_ms(220.0, 0.5, 60.0, 1500.0);
                }
                if c.is_ascii_digit() || (!c.is_alphanumeric() && !c.is_whitespace()) {
                    gap *= 1.25;
                }
                if rand::random::<f64>() < 0.03 {
                    gap += human_ms(500.0, 0.5, 150.0, 2500.0);
                }
                last_down + gap
            }
        };
        // No overlap on the same key, nor across a Shift change.
        if prev == Some(c) || shifted != shift {
            down = down.max(all_up + human_ms(25.0, 0.5, 5.0, 120.0));
        }
        if let Some(&up) = key_up.get(&c) {
            down = down.max(up + human_ms(25.0, 0.5, 5.0, 120.0));
        }
        if shifted && !shift {
            let at = (down - human_ms(70.0, 0.4, 25.0, 250.0)).max(all_up + 5.0);
            ev.push((at, KeyEvent::ShiftDown));
            down = down.max(at + human_ms(45.0, 0.4, 15.0, 150.0));
            shift = true;
        } else if !shifted && shift {
            let at = all_up + human_ms(35.0, 0.5, 5.0, 150.0);
            ev.push((at, KeyEvent::ShiftUp));
            down = down.max(at + human_ms(30.0, 0.4, 10.0, 150.0));
            shift = false;
        }
        let up = down + human_ms(85.0, 0.3, 35.0, 250.0);
        ev.push((down, KeyEvent::Down(c)));
        ev.push((up, KeyEvent::Up(c)));
        last_down = down;
        all_up = all_up.max(up);
        key_up.insert(c, up);
        prev = Some(c);
    }
    if shift {
        ev.push((all_up + human_ms(35.0, 0.5, 5.0, 150.0), KeyEvent::ShiftUp));
    }
    let end = ev.iter().map(|e| e.0).fold(0.0, f64::max);
    let scale = (30_000.0 / end.max(1.0)).min(1.0);
    ev.sort_by(|a, b| a.0.total_cmp(&b.0));
    ev.into_iter().map(|(t, e)| ((t * scale).round() as u64, e)).collect()
}

/// A mouse path from one point to another, as (x, y, ms since the previous point)
/// steps at an uneven 8–20 ms, as a mouse reports. Its time follows Fitts's law
/// (longer for far and small targets); it bends rather than runs straight,
/// speeds up and slows down along a minimum-jerk profile that peaks a little
/// early, trembles slightly mid-way, and on long moves often overshoots or falls
/// short and then corrects. `size` is the target's smaller side; points stay
/// inside the `bounds` viewport.
fn mouse_path(from: (f64, f64), to: (f64, f64), size: f64, bounds: (f64, f64)) -> Vec<(f64, f64, u64)> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 2.0 {
        return vec![(to.0, to.1, human_ms(50.0, 0.4, 15.0, 150.0) as u64)];
    }
    let fitts = (dist / size.max(8.0) + 1.0).log2();
    let total = (rnd(80.0, 140.0) + 130.0 * fitts * human_ms(1.0, 0.2, 0.6, 1.6)).clamp(120.0, 1600.0);
    let mut out = Vec::new();
    let mut last = (from.0.round(), from.1.round());
    if dist > 200.0 && rand::random::<f64>() < 0.6 {
        let (ux, uy) = (dx / dist, dy / dist);
        let miss = dist * rnd(0.03, 0.08) * if rand::random::<f64>() < 0.75 { 1.0 } else { -1.0 };
        let side = rnd(-0.02, 0.02) * dist;
        let near = (
            (to.0 + ux * miss - uy * side).clamp(1.0, (bounds.0 - 2.0).max(1.0)),
            (to.1 + uy * miss + ux * side).clamp(1.0, (bounds.1 - 2.0).max(1.0)),
        );
        segment(&mut out, &mut last, from, near, total * rnd(0.8, 0.9), 0.3, bounds);
        // The correction: a short look, then a small, nearly straight move.
        if let Some(p) = out.last_mut() {
            p.2 += human_ms(50.0, 0.5, 10.0, 200.0) as u64;
        }
        segment(&mut out, &mut last, near, to, human_ms(120.0, 0.3, 60.0, 300.0), 0.1, bounds);
    } else {
        segment(&mut out, &mut last, from, to, total, 0.3, bounds);
    }
    out
}

/// Adds the points of one movement to the path, skipping points that would not
/// move the pointer a whole pixel (a mouse reports none) and adding their time to
/// the next. `bend` is how far, as a share of the distance, the curve may swing;
/// points stay inside the viewport, since WebDriver refuses a move outside it.
fn segment(
    out: &mut Vec<(f64, f64, u64)>,
    last: &mut (f64, f64),
    from: (f64, f64),
    to: (f64, f64),
    ms: f64,
    bend: f64,
    bounds: (f64, f64),
) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let dist = (dx * dx + dy * dy).sqrt().max(1.0);
    let (nx, ny) = (-dy / dist, dx / dist);
    let ctrl = |t: f64| {
        let off = rnd(-bend, bend) * dist;
        (from.0 + dx * t + nx * off, from.1 + dy * t + ny * off)
    };
    let (c1, c2) = (ctrl(rnd(0.2, 0.4)), ctrl(rnd(0.6, 0.8)));
    let skew = rnd(0.8, 1.0);
    let tremor = (dist / 200.0).clamp(0.3, 1.2);
    let (mut t, mut since) = (0.0, 0.0);
    loop {
        let step = rnd(8.0, 20.0);
        t += step;
        since += step;
        let done = t >= ms;
        let (x, y) = if done {
            since -= t - ms;
            to
        } else {
            let tau = (t / ms).powf(skew);
            let s = tau * tau * tau * (10.0 - 15.0 * tau + 6.0 * tau * tau);
            let u = 1.0 - s;
            let x = u * u * u * from.0 + 3.0 * u * u * s * c1.0 + 3.0 * u * s * s * c2.0 + s * s * s * to.0;
            let y = u * u * u * from.1 + 3.0 * u * u * s * c1.1 + 3.0 * u * s * s * c2.1 + s * s * s * to.1;
            let shake = tremor * (std::f64::consts::PI * tau).sin();
            (
                (x + rnd(-shake, shake)).clamp(1.0, (bounds.0 - 2.0).max(1.0)).round(),
                (y + rnd(-shake, shake)).clamp(1.0, (bounds.1 - 2.0).max(1.0)).round(),
            )
        };
        match out.last_mut() {
            // Already there: the time goes to the point that got there.
            Some(p) if (x, y) == *last => {
                if done {
                    p.2 += since.round() as u64;
                }
            }
            _ => {
                out.push((x, y, since.round().max(1.0) as u64));
                *last = (x, y);
                since = 0.0;
            }
        }
        if done {
            return;
        }
    }
}

/// How far the page must scroll down (negative: up) to show the element well, in
/// CSS pixels, or 0 when it is in view: wholly with some room around it, or for an
/// element taller than most of the viewport, over at least half of it.
fn scroll_needed(t: &Target) -> f64 {
    let bottom = t.top + t.height;
    if t.height > t.vh * 0.7 {
        let seen = bottom.min(t.vh) - t.top.max(0.0);
        return if seen >= t.vh * 0.5 { 0.0 } else { t.top - t.vh * 0.15 };
    }
    let margin = (t.vh * 0.08).min(60.0);
    if t.top >= margin && bottom <= t.vh - margin {
        return 0.0;
    }
    t.top + t.height / 2.0 - t.vh / 2.0
}

fn x_in_view(t: &Target) -> bool {
    let mid = t.left + t.width / 2.0;
    mid >= 0.0 && mid <= t.vw
}

/// Pixels one wheel notch scrolls, as on Linux.
const WHEEL_NOTCH: f64 = 53.0;

/// The browser to drive: Firefox first, then Chromium.
fn find_browser() -> Option<(Kind, String)> {
    let names = [
        (Kind::Firefox, "firefox"),
        (Kind::Firefox, "firefox-esr"),
        (Kind::Chromium, "chromium"),
        (Kind::Chromium, "chromium-browser"),
        (Kind::Chromium, "google-chrome"),
        (Kind::Chromium, "google-chrome-stable"),
    ];
    names.into_iter().find(|(_, name)| on_path(name).is_some()).map(|(kind, name)| (kind, name.to_string()))
}

pub fn available() -> bool {
    find_browser().is_some()
}

/// Firefox's sandbox holds without user namespaces (seccomp-bpf, as in containers,
/// which lack them) and as root, so it stays on unless GX_BROWSER_NO_SANDBOX is set.
fn firefox_no_sandbox() -> bool {
    std::env::var_os("GX_BROWSER_NO_SANDBOX").is_some()
}

/// Chromium will not start its sandbox as root or without user namespaces; then, or
/// when GX_BROWSER_NO_SANDBOX or GX_CHROMIUM_NO_SANDBOX is set, it runs without one.
async fn chromium_no_sandbox() -> bool {
    if (unsafe { libc::geteuid() }) == 0
        || std::env::var_os("GX_BROWSER_NO_SANDBOX").is_some()
        || std::env::var_os("GX_CHROMIUM_NO_SANDBOX").is_some()
    {
        return true;
    }
    let probe = tokio::process::Command::new("unshare")
        .args(["--user", "true"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    // Without unshare there is no telling; assume they work, as on most hosts.
    matches!(probe, Ok(s) if !s.success())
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
        let display = browser_display().await;
        let headless = display.is_none();
        // A Firefox already listening: one this gx-vm started before its session was
        // dropped, or one left by an earlier gx-vm.
        if let Ok((ws, _)) = tokio_tungstenite::connect_async(url.as_str()).await {
            match Self::firefox_session(None, ws, headless).await {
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
        match &display {
            Some(d) => {
                cmd.env("DISPLAY", d).args(["--width", "1280", "--height", "800"]);
            }
            // A screen larger than the page, as people's are (headless Firefox's is 1366x768).
            None => {
                cmd.arg("--headless").env("MOZ_HEADLESS_WIDTH", "1920").env("MOZ_HEADLESS_HEIGHT", "1080");
            }
        }
        if firefox_no_sandbox() {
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
                return Self::firefox_session(Some(child), ws, headless).await;
            }
        }
        anyhow::bail!("Firefox did not open WebDriver BiDi on port {DEBUG_PORT}")
    }

    async fn firefox_session(
        child: Option<tokio::process::Child>,
        ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
        headless: bool,
    ) -> anyhow::Result<Self> {
        let mut s = Self {
            _child: child,
            ws,
            next_id: 1,
            kind: Kind::Firefox,
            context: String::new(),
            mouse: start_mouse(),
            headless,
        };
        s.call("session.new", json!({ "capabilities": {} })).await?;
        if let Err(e) = s.call("script.addPreloadScript", json!({ "functionDeclaration": preload(false) })).await {
            tracing::warn!("cannot install the page script: {e:#}");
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
        if self.headless {
            let viewport = json!({ "context": context, "viewport": { "width": 1280, "height": 800 } });
            self.call("browsingContext.setViewport", viewport).await?;
        }
        Ok(context)
    }

    async fn start_chromium(bin: String) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).build()?;
        let mut child = None;
        let display = browser_display().await;
        if !devtools_up(&http).await {
            let mut cmd = tokio::process::Command::new(bin);
            cmd.args([
                &format!("--remote-debugging-port={DEBUG_PORT}"),
                "--user-data-dir=/tmp/gx-chromium",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-dev-shm-usage",
                "--window-size=1280,800",
                // Else navigator.webdriver is true.
                "--disable-blink-features=AutomationControlled",
            ]);
            if chromium_no_sandbox().await {
                cmd.arg("--no-sandbox");
            }
            match &display {
                Some(d) => {
                    cmd.env("DISPLAY", d);
                }
                None => {
                    cmd.arg("--headless=new");
                }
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
        let mut s = Self {
            _child: child,
            ws,
            next_id: 1,
            kind: Kind::Chromium,
            context: String::new(),
            mouse: start_mouse(),
            headless: display.is_none(),
        };
        // Chromium runs scripts on new documents only for sessions with Page enabled.
        // Its frames on other sites run in other processes, out of this session's reach,
        // so the authenticator stays in the page itself.
        let source = format!("({})();", preload(true));
        let installed = match s.call("Page.enable", json!({})).await {
            Ok(_) => s.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source })).await,
            Err(e) => Err(e),
        };
        if let Err(e) = installed {
            tracing::warn!("cannot install the page script: {e:#}");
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
        self.eval_in(&Frame::default(), expr).await
    }

    /// The browsing context a frame's scripts run in.
    fn ctx_of(&self, f: &Frame) -> String {
        f.hops.last().map_or_else(|| self.context.clone(), |h| h.context.clone())
    }

    /// A command for a frame: a frame that went away is no reason to drop the tab.
    async fn call_in(&mut self, ctx: &str, method: &str, params: Value) -> anyhow::Result<Value> {
        match self.call(method, params).await {
            Err(e) if is_tab_gone(&e) && ctx != self.context => Err(anyhow::anyhow!("the frame went away")),
            r => r,
        }
    }

    /// Evaluates in a frame (Firefox) and gives the result as BiDi serialized it.
    async fn eval_raw(&mut self, ctx: &str, expr: &str) -> anyhow::Result<Value> {
        let params = json!({
            "expression": expr,
            "target": { "context": ctx },
            "awaitPromise": true,
            "resultOwnership": "none",
            "serializationOptions": { "maxObjectDepth": 3 },
        });
        let r = self.call_in(ctx, "script.evaluate", params).await?;
        if r["type"] == "exception" {
            anyhow::bail!("JavaScript error: {}", r["exceptionDetails"]["text"].as_str().unwrap_or("exception"));
        }
        Ok(r["result"].clone())
    }

    async fn eval_in(&mut self, f: &Frame, expr: &str) -> anyhow::Result<Value> {
        if self.kind == Kind::Firefox {
            let ctx = self.ctx_of(f);
            let params = json!({
                "expression": expr,
                "target": { "context": ctx },
                "awaitPromise": true,
                "resultOwnership": "none",
                "serializationOptions": { "maxObjectDepth": 20 },
            });
            let r = self.call_in(&ctx, "script.evaluate", params).await?;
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

    /// Types text into the focused element one key at a time, at a person's pace. Keys
    /// for a field in a frame go to the frame: one on another site runs in its own
    /// process, which keys sent to the tab do not reach.
    async fn insert_text(&mut self, f: &Frame, text: &str) -> anyhow::Result<()> {
        let ctx = self.ctx_of(f);
        let timeline = key_timeline(text);
        if self.kind == Kind::Firefox {
            // In chunks, so no one command runs long; each ends with every key up.
            let (mut actions, mut last, mut held) = (Vec::new(), 0u64, 0i32);
            for (at, ev) in timeline {
                if at > last {
                    actions.push(json!({ "type": "pause", "duration": at - last }));
                    last = at;
                }
                let (kind, value) = match ev {
                    KeyEvent::Down(c) => ("keyDown", webdriver_key(&c.to_string()).unwrap_or_default()),
                    KeyEvent::Up(c) => ("keyUp", webdriver_key(&c.to_string()).unwrap_or_default()),
                    KeyEvent::ShiftDown => ("keyDown", "\u{E008}".to_string()),
                    KeyEvent::ShiftUp => ("keyUp", "\u{E008}".to_string()),
                };
                held += if kind == "keyDown" { 1 } else { -1 };
                actions.push(json!({ "type": kind, "value": value }));
                if held == 0 && actions.len() >= 160 {
                    self.perform_keys(&ctx, std::mem::take(&mut actions)).await?;
                }
            }
            if !actions.is_empty() {
                self.perform_keys(&ctx, actions).await?;
            }
            return Ok(());
        }
        // Each event at its time from the start, so the commands' own latency does
        // not pile up into the gaps.
        let start = tokio::time::Instant::now();
        let mut shift = false;
        for (at, ev) in timeline {
            tokio::time::sleep_until(start + Duration::from_millis(at)).await;
            let params = match ev {
                KeyEvent::ShiftDown | KeyEvent::ShiftUp => {
                    shift = ev == KeyEvent::ShiftDown;
                    json!({
                        "type": if shift { "rawKeyDown" } else { "keyUp" },
                        "key": "Shift", "code": "ShiftLeft", "windowsVirtualKeyCode": 16,
                        "modifiers": if shift { 8 } else { 0 },
                    })
                }
                KeyEvent::Down(c) | KeyEvent::Up(c) => {
                    let down = matches!(ev, KeyEvent::Down(_));
                    let mut p = match c {
                        '\n' | '\t' => {
                            let (d, u) = key_params(if c == '\n' { "Enter" } else { "Tab" });
                            if down {
                                d
                            } else {
                                u
                            }
                        }
                        c if down => {
                            let (c, plain) = (c.to_string(), c.to_lowercase().to_string());
                            json!({ "type": "keyDown", "key": c, "text": c, "unmodifiedText": plain })
                        }
                        c => json!({ "type": "keyUp", "key": c.to_string() }),
                    };
                    p["modifiers"] = json!(if shift { 8 } else { 0 });
                    p
                }
            };
            self.call("Input.dispatchKeyEvent", params).await?;
        }
        Ok(())
    }

    /// Where the element is, scrolling it into view the instant way when `jump`.
    async fn measure(&mut self, sel_js: &str, jump: bool) -> anyhow::Result<Option<Target>> {
        self.measure_in(&Frame::default(), sel_js, jump).await
    }

    /// Where the element is in its frame's own viewport.
    async fn measure_in(&mut self, f: &Frame, sel_js: &str, jump: bool) -> anyhow::Result<Option<Target>> {
        let scroll =
            if jump { "el.scrollIntoView({block:'center', inline:'center', behavior:'instant'});" } else { "" };
        let js = format!(
            "(() => {{ const el = document.querySelector({sel_js}); if (!el) return null; {scroll} \
             const r = el.getBoundingClientRect(); return [r.left, r.top, r.width, r.height, innerWidth, innerHeight]; }})()"
        );
        let v = self.eval_in(f, &js).await?;
        let Some(a) = v.as_array() else { return Ok(None) };
        let n = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Ok(Some(Target { left: n(0), top: n(1), width: n(2), height: n(3), vw: n(4), vh: n(5) }))
    }

    /// Brings the element into view and returns where it is, or None if nothing
    /// matches. It scrolls with the mouse wheel, as a person would; an element the
    /// wheel cannot bring (in a scroller away from the pointer, off to the side)
    /// is jumped to. In a frame, the box is in the page's viewport: each iframe on the
    /// way is brought into view in its document (the outermost with the wheel), then
    /// the element in its frame.
    async fn locate_in(&mut self, f: &Frame, sel_js: &str) -> anyhow::Result<Option<Target>> {
        if f.hops.is_empty() {
            return self.locate_top(sel_js).await;
        }
        for (i, hop) in f.hops.iter().enumerate() {
            let parent = Frame { hops: f.hops[..i].to_vec() };
            let found = if i == 0 {
                self.locate_top(&hop.selector).await?
            } else {
                self.in_frame_view(&parent, &hop.selector).await?
            };
            if found.is_none() {
                anyhow::bail!("the frame {} is gone", hop.selector);
            }
        }
        let Some(mut t) = self.in_frame_view(f, sel_js).await? else { return Ok(None) };
        let (ox, oy) = self.frame_offset(f).await?;
        let (vw, vh) = self.viewport().await?;
        t.left += ox;
        t.top += oy;
        (t.vw, t.vh) = (vw, vh);
        Ok(Some(t))
    }

    /// The element in its frame's own viewport, jumped to when it is out of it.
    async fn in_frame_view(&mut self, f: &Frame, sel_js: &str) -> anyhow::Result<Option<Target>> {
        let Some(t) = self.measure_in(f, sel_js, false).await? else { return Ok(None) };
        if scroll_needed(&t) != 0.0 || !x_in_view(&t) {
            return self.measure_in(f, sel_js, true).await;
        }
        Ok(Some(t))
    }

    async fn viewport(&mut self) -> anyhow::Result<(f64, f64)> {
        let v = self.eval("[innerWidth, innerHeight]").await?;
        let n = |i: usize| v.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Ok((n(0), n(1)))
    }

    /// Where each iframe on the way to the frame starts in its document's viewport.
    async fn hop_origins(&mut self, f: &Frame) -> anyhow::Result<Vec<(f64, f64)>> {
        let mut out = Vec::new();
        for hop in &f.hops {
            let r = self.eval_raw(&hop.parent.clone(), &format!("({IFRAME_ORIGIN_JS})({})", hop.selector)).await?;
            let v = remote_to_json(&r);
            let n = |i: usize| v.get(i).and_then(Value::as_f64);
            match (n(0), n(1)) {
                (Some(x), Some(y)) => out.push((x, y)),
                _ => anyhow::bail!("the frame {} is gone", hop.selector),
            }
        }
        Ok(out)
    }

    /// Where the frame's viewport starts in the page's.
    async fn frame_offset(&mut self, f: &Frame) -> anyhow::Result<(f64, f64)> {
        Ok(self.hop_origins(f).await?.into_iter().fold((0.0, 0.0), |(x, y), (dx, dy)| (x + dx, y + dy)))
    }

    /// Resolves a `frame` argument (iframe selectors joined by `>>`) to the frame.
    async fn frame(&mut self, spec: Option<&str>) -> anyhow::Result<Frame> {
        let Some(spec) = spec.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(Frame::default()) };
        if self.kind != Kind::Firefox {
            anyhow::bail!("this computer's browser is Chromium, which the browser tool drives in the page only, not in its frames");
        }
        let mut f = Frame::default();
        for part in spec.split(">>").map(str::trim) {
            if part.is_empty() {
                anyhow::bail!("frame {spec:?} has an empty selector");
            }
            let parent = self.ctx_of(&f);
            let selector = serde_json::to_string(part)?;
            let r = self.eval_raw(&parent, &format!("({IFRAME_JS})({selector})")).await?;
            let context = match (r["type"].as_str(), r["value"].as_str()) {
                (Some("window"), _) => r["value"]["context"].as_str().unwrap_or("").to_string(),
                (_, Some("not a frame")) => anyhow::bail!("{part:?} is not an iframe"),
                (_, Some("empty")) => anyhow::bail!("the frame {part:?} has no document yet"),
                _ => anyhow::bail!("no iframe matches {part:?}"),
            };
            if context.is_empty() {
                anyhow::bail!("the frame {part:?} has no document yet");
            }
            f.hops.push(Hop { parent, selector, context });
        }
        Ok(f)
    }

    /// The URLs of the page and of each frame on the way to `f`, as the browser
    /// reports them.
    async fn chain_urls(&mut self, f: &Frame) -> anyhow::Result<Vec<String>> {
        let mut urls = vec![self.top_url().await?];
        for hop in &f.hops {
            urls.push(self.url_of(&hop.context.clone()).await?);
        }
        Ok(urls)
    }

    /// The URL a browsing context shows (Firefox).
    async fn url_of(&mut self, ctx: &str) -> anyhow::Result<String> {
        let tree = self.call_in(ctx, "browsingContext.getTree", json!({ "root": ctx, "maxDepth": 0 })).await?;
        Ok(tree["contexts"].get(0).and_then(|c| c["url"].as_str()).unwrap_or("").to_string())
    }

    /// Every frame of the page, outermost first, with its parent and URL (Firefox).
    async fn all_frames(&mut self) -> anyhow::Result<Vec<(String, String, String)>> {
        let tree = self.call("browsingContext.getTree", json!({ "root": self.context })).await?;
        let mut out = Vec::new();
        let mut queue: Vec<(String, Value)> = tree["contexts"]
            .get(0)
            .and_then(|c| c["children"].as_array())
            .map(|c| c.iter().map(|c| (self.context.clone(), c.clone())).collect())
            .unwrap_or_default();
        while !queue.is_empty() && out.len() < MAX_FRAMES {
            let (parent, c) = queue.remove(0);
            let id = c["context"].as_str().unwrap_or("").to_string();
            for child in c["children"].as_array().into_iter().flatten() {
                queue.push((id.clone(), child.clone()));
            }
            out.push((id, parent, c["url"].as_str().unwrap_or("").to_string()));
        }
        Ok(out)
    }

    /// A line per visible frame of the page, for the result of a page change.
    async fn frames_summary(&mut self) -> String {
        if self.kind != Kind::Firefox {
            return String::new();
        }
        let ctx = self.context.clone();
        let (r, frames) = match (self.eval_raw(&ctx, FRAMES_JS).await, self.all_frames().await) {
            (Ok(r), Ok(f)) => (r, f),
            (Err(e), _) | (_, Err(e)) => {
                tracing::warn!("cannot list the page's frames: {e:#}");
                return String::new();
            }
        };
        let mut lines = Vec::new();
        for pair in r["value"].as_array().into_iter().flatten() {
            let sel = pair["value"][0]["value"].as_str().unwrap_or("");
            let win = pair["value"][1]["value"]["context"].as_str().unwrap_or("");
            let url = frames.iter().find(|(id, _, _)| id == win).map(|(_, _, u)| u.as_str()).unwrap_or("");
            let url: String = url.chars().take(120).collect();
            if !sel.is_empty() {
                lines.push(format!("- {sel} {url}"));
            }
        }
        if lines.is_empty() {
            return String::new();
        }
        format!("\nframes (pass frame to work inside one):\n{}", lines.join("\n"))
    }

    /// `locate_in` for the page itself.
    async fn locate_top(&mut self, sel_js: &str) -> anyhow::Result<Option<Target>> {
        let Some(mut t) = self.measure(sel_js, false).await? else { return Ok(None) };
        if t.width >= 1.0 && t.height >= 1.0 && scroll_needed(&t) != 0.0 && x_in_view(&t) {
            match self.wheel_into_view(sel_js, t).await? {
                Some(w) => t = w,
                None => return Ok(None),
            }
        }
        if scroll_needed(&t) != 0.0 || !x_in_view(&t) {
            return self.measure(sel_js, true).await;
        }
        Ok(Some(t))
    }

    /// Turns the wheel under the pointer in flicks of a few notches until the
    /// element is in view, it stops moving, or 30 flicks are done; returns where
    /// it last was.
    async fn wheel_into_view(&mut self, sel_js: &str, mut t: Target) -> anyhow::Result<Option<Target>> {
        for _ in 0..30 {
            let need = scroll_needed(&t);
            if need == 0.0 {
                break;
            }
            let most = if need.abs() > 1500.0 { rnd(3.0, 9.0) } else { rnd(2.0, 6.0) };
            let notches = ((need.abs() / WHEEL_NOTCH).round().max(1.0)).min(most.floor()) as usize;
            let delta = (WHEEL_NOTCH * need.signum()) as i64;
            self.wheel(notches, delta, &t).await?;
            tokio::time::sleep(Duration::from_millis(human_ms(250.0, 0.4, 100.0, 800.0) as u64)).await;
            let Some(now) = self.measure(sel_js, false).await? else { return Ok(None) };
            let moved = (now.top - t.top).abs() >= 1.0;
            t = now;
            if !moved {
                break;
            }
        }
        Ok(Some(t))
    }

    /// Turns the wheel `notches` times by `delta` pixels at the pointer.
    async fn wheel(&mut self, notches: usize, delta: i64, t: &Target) -> anyhow::Result<()> {
        let x = self.mouse.0.clamp(1.0, (t.vw - 2.0).max(1.0)).round() as i64;
        let y = self.mouse.1.clamp(1.0, (t.vh - 2.0).max(1.0)).round() as i64;
        let gaps: Vec<u64> = (0..notches).map(|_| human_ms(45.0, 0.4, 12.0, 160.0) as u64).collect();
        if self.kind == Kind::Firefox {
            let mut actions = Vec::new();
            for (i, gap) in gaps.into_iter().enumerate() {
                if i > 0 {
                    actions.push(json!({ "type": "pause", "duration": gap }));
                }
                actions.push(
                    json!({ "type": "scroll", "x": x, "y": y, "deltaX": 0, "deltaY": delta, "origin": "viewport" }),
                );
            }
            let params = json!({
                "context": self.context,
                "actions": [{ "type": "wheel", "id": "gx-wheel", "actions": actions }],
            });
            return self.call("input.performActions", params).await.map(drop);
        }
        for (i, gap) in gaps.into_iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            let params = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": 0, "deltaY": delta });
            self.call("Input.dispatchMouseEvent", params).await?;
        }
        Ok(())
    }

    /// A point inside the element that a click there would reach, or None when the
    /// element has no size or something covers it. In a frame (`t` in the page's
    /// viewport) the point must hit each iframe on the way, then the element.
    async fn click_point_in(&mut self, f: &Frame, sel_js: &str, t: &Target) -> anyhow::Result<Option<(f64, f64)>> {
        if t.width < 1.0 || t.height < 1.0 {
            return Ok(None);
        }
        let x = (t.left + t.width * rnd(0.3, 0.7)).clamp(1.0, (t.vw - 2.0).max(1.0)).round();
        let y = (t.top + t.height * rnd(0.3, 0.7)).clamp(1.0, (t.vh - 2.0).max(1.0)).round();
        let hits = |sel: &str, px: f64, py: f64| {
            format!(
                "(() => {{ const el = document.querySelector({sel}); const hit = document.elementFromPoint({px}, {py}); \
                 return !!(el && hit && (el === hit || el.contains(hit))); }})()"
            )
        };
        let origins = self.hop_origins(f).await?;
        let (mut px, mut py) = (x, y);
        for (i, hop) in f.hops.iter().enumerate() {
            let parent = Frame { hops: f.hops[..i].to_vec() };
            if self.eval_in(&parent, &hits(&hop.selector, px, py)).await? != true {
                return Ok(None);
            }
            px -= origins[i].0;
            py -= origins[i].1;
        }
        Ok((self.eval_in(f, &hits(sel_js, px, py)).await? == true).then_some((x, y)))
    }

    /// Moves the mouse to (x, y) on the element along a curve and clicks with the
    /// left button, as a person would; the page gets real (trusted) mouse events. For
    /// an element in a frame (x, y in the page's viewport), the pointer moves in the
    /// page until it enters the frame and in the frame from there, and clicks in the
    /// frame: one on another site runs in its own process, which events sent to the tab
    /// do not reach.
    async fn human_click(&mut self, f: &Frame, (x, y): (f64, f64), t: &Target) -> anyhow::Result<()> {
        let path = mouse_path(self.mouse, (x, y), t.width.min(t.height), (t.vw, t.vh));
        let aim = human_ms(110.0, 0.45, 30.0, 500.0) as u64;
        let press = human_ms(95.0, 0.3, 40.0, 250.0) as u64;
        if self.kind == Kind::Firefox {
            let (ox, oy, fw, fh) = if f.hops.is_empty() {
                (0.0, 0.0, f64::INFINITY, f64::INFINITY)
            } else {
                let (ox, oy) = self.frame_offset(f).await?;
                let v = self.eval_in(f, "[innerWidth, innerHeight]").await?;
                let n = |i: usize| v.get(i).and_then(Value::as_f64).unwrap_or(1.0).max(1.0);
                (ox, oy, n(0), n(1))
            };
            let inside = |px: f64, py: f64| px >= ox && py >= oy && px < ox + fw && py < oy + fh;
            // The last point is the target, so some part of the path is in the frame.
            let split = path.iter().position(|&(px, py, _)| inside(px, py)).unwrap_or(path.len().saturating_sub(1));
            let mv = |px: f64, py: f64, ms: u64| json!({ "type": "pointerMove", "x": px.round() as i64, "y": py.round() as i64, "duration": ms, "origin": "viewport" });
            if split > 0 {
                let outer: Vec<Value> = path[..split].iter().map(|&(px, py, ms)| mv(px, py, ms)).collect();
                let top = self.context.clone();
                self.pointer_actions(&top, outer).await?;
            }
            let mut actions: Vec<Value> = path[split..]
                .iter()
                .map(|&(px, py, ms)| mv((px - ox).clamp(0.0, fw - 1.0), (py - oy).clamp(0.0, fh - 1.0), ms))
                .collect();
            actions.push(json!({ "type": "pause", "duration": aim }));
            actions.push(json!({ "type": "pointerDown", "button": 0 }));
            actions.push(json!({ "type": "pause", "duration": press }));
            actions.push(json!({ "type": "pointerUp", "button": 0 }));
            let ctx = self.ctx_of(f);
            self.pointer_actions(&ctx, actions).await?;
        } else {
            // Each point at its time from the start, so latency does not pile up.
            let (start, mut at) = (tokio::time::Instant::now(), 0);
            for (px, py, ms) in path {
                at += ms;
                tokio::time::sleep_until(start + Duration::from_millis(at)).await;
                self.call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": px, "y": py })).await?;
            }
            tokio::time::sleep(Duration::from_millis(aim)).await;
            let at =
                |kind: &str| json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1 });
            self.call("Input.dispatchMouseEvent", at("mousePressed")).await?;
            tokio::time::sleep(Duration::from_millis(press)).await;
            self.call("Input.dispatchMouseEvent", at("mouseReleased")).await?;
        }
        self.mouse = (x, y);
        Ok(())
    }

    async fn pointer_actions(&mut self, ctx: &str, actions: Vec<Value>) -> anyhow::Result<()> {
        let params = json!({
            "context": ctx,
            "actions": [{ "type": "pointer", "id": "gx-mouse", "parameters": { "pointerType": "mouse" }, "actions": actions }],
        });
        self.call_in(ctx, "input.performActions", params).await.map(drop)
    }

    async fn press(&mut self, f: &Frame, key: &str) -> anyhow::Result<()> {
        let ctx = self.ctx_of(f);
        let hold = human_ms(90.0, 0.3, 40.0, 250.0) as u64;
        if self.kind == Kind::Firefox {
            let k = webdriver_key(key).ok_or_else(|| anyhow::anyhow!("unsupported key {key:?}"))?;
            let hold = json!({ "type": "pause", "duration": hold });
            return self
                .perform_keys(
                    &ctx,
                    vec![json!({ "type": "keyDown", "value": k }), hold, json!({ "type": "keyUp", "value": k })],
                )
                .await;
        }
        let (down, up) = key_params(key);
        self.call("Input.dispatchKeyEvent", down).await?;
        tokio::time::sleep(Duration::from_millis(hold)).await;
        self.call("Input.dispatchKeyEvent", up).await?;
        Ok(())
    }

    async fn perform_keys(&mut self, ctx: &str, actions: Vec<Value>) -> anyhow::Result<()> {
        let params = json!({
            "context": ctx,
            "actions": [{ "type": "key", "id": "gx-keyboard", "actions": actions }],
        });
        self.call_in(ctx, "input.performActions", params).await.map(drop)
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

    /// The WebAuthn request the page or one of its frames waits on, if any, with the
    /// frame's browsing context (`None` for the page); `None` also when the page has no
    /// passkey script (it was loaded before the browser got one).
    async fn passkey_pending(&mut self) -> anyhow::Result<Option<(Option<String>, Value)>> {
        const JS: &str = "(b => b ? b.pending() : null)(window[Symbol.for('gx.passkeys')])";
        let parse = |v: Value| v.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
        if let Some(r) = parse(self.eval(JS).await?) {
            return Ok(Some((None, r)));
        }
        if self.kind != Kind::Firefox {
            return Ok(None);
        }
        for (id, _, _) in self.all_frames().await.unwrap_or_default() {
            // A frame may go away while it is asked; that is no reason to fail.
            if let Ok(v) = self.eval_raw(&id, JS).await {
                if let Some(r) = parse(remote_to_json(&v)) {
                    return Ok(Some((Some(id), r)));
                }
            }
        }
        Ok(None)
    }

    /// Why a frame may not use passkeys, if it may not: as in a browser, a frame on
    /// another origin than the page needs its iframe to allow it
    /// (`allow="publickey-credentials-get"`, or `-create` to make one), and so does
    /// every such frame around it.
    async fn passkey_blocked(&mut self, frame: &str, kind: &str) -> anyhow::Result<Option<String>> {
        let feature = if kind == "create" { "publickey-credentials-create" } else { "publickey-credentials-get" };
        let frames = self.all_frames().await?;
        let top = vault_origin(&self.top_url().await?);
        let mut at = frame.to_string();
        while let Some((_, parent, url)) = frames.iter().find(|(id, _, _)| *id == at).cloned() {
            if vault_origin(&url) != top {
                let js = "Array.from(document.querySelectorAll('iframe, frame')).map((el) => [el.contentWindow, el.getAttribute('allow') || ''])";
                let r = self.eval_raw(&parent, js).await?;
                let allow = r["value"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|p| p["value"][0]["value"]["context"].as_str() == Some(at.as_str()))
                    .and_then(|p| p["value"][1]["value"].as_str())
                    .unwrap_or("")
                    .to_string();
                if !allows(&allow, feature) {
                    return Ok(Some(format!(
                        "the frame from {} is on another site than the page, and its iframe does not allow {feature}",
                        url_host(&url).unwrap_or_default()
                    )));
                }
            }
            if parent == self.context {
                break;
            }
            at = parent;
        }
        Ok(None)
    }

    /// Clicks into a field as a person would, unless it already has focus, and leaves
    /// the caret at the end of what is there. Keys then go to it: in a frame, only when
    /// each iframe on the way is the active element of its document too.
    async fn focus_field(&mut self, selector: &str, f: &Frame) -> anyhow::Result<()> {
        let sel = serde_json::to_string(selector)?;
        let target =
            self.locate_in(f, &sel).await?.ok_or_else(|| anyhow::anyhow!("no element matches {selector:?}"))?;
        let has = format!("document.querySelector({sel}).contains(document.activeElement)");
        if !(self.eval_in(f, &has).await? == true && self.frames_active(f).await?) {
            if let Some((x, y)) = self.click_point_in(f, &sel, &target).await? {
                self.human_click(f, (x, y), &target).await?;
                tokio::time::sleep(Duration::from_millis(human_ms(250.0, 0.4, 100.0, 900.0) as u64)).await;
            }
        }
        let js = format!(
            "(() => {{ const el = document.querySelector({sel}); if (!el) return 'not found'; \
             if (!el.contains(document.activeElement)) el.focus(); const a = document.activeElement; \
             if (!a || a.tagName === 'IFRAME' || a.tagName === 'FRAME') return 'frame'; \
             if (typeof a.value === 'string') {{ try {{ a.setSelectionRange(a.value.length, a.value.length); }} catch (e) {{}} }} \
             return 'ok'; }})()"
        );
        match self.eval_in(f, &js).await?.as_str() {
            Some("ok") => {}
            Some("frame") => {
                anyhow::bail!("{selector:?} is an iframe; pass it as frame and the field inside it as selector")
            }
            _ => anyhow::bail!("no element matches {selector:?}"),
        }
        if !self.frames_active(f).await? {
            anyhow::bail!("{selector:?} cannot get the keyboard: something covers it; scroll or close what is over it");
        }
        Ok(())
    }

    /// Whether each iframe on the way to the frame is the active element of its
    /// document, so that keys pressed in the page reach the frame.
    async fn frames_active(&mut self, f: &Frame) -> anyhow::Result<bool> {
        for (i, hop) in f.hops.iter().enumerate() {
            let parent = Frame { hops: f.hops[..i].to_vec() };
            let js = format!("document.activeElement === document.querySelector({})", hop.selector);
            if self.eval_in(&parent, &js).await? != true {
                return Ok(false);
            }
        }
        Ok(true)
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
                let out = VmOutput::text(format!("{}{}", s.summary().await?, s.frames_summary().await));
                Ok(with_passkey_request(s, out).await)
            }
            BrowserAction::Click { selector, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                let sel = sel_js(&selector);
                let target =
                    s.locate_in(&f, &sel).await?.ok_or_else(|| anyhow::anyhow!("no element matches {selector:?}"))?;
                match s.click_point_in(&f, &sel, &target).await? {
                    Some(point) => s.human_click(&f, point, &target).await?,
                    // Hidden or covered: a mouse cannot reach it, so click it from script.
                    None => {
                        s.eval_in(&f, &format!("document.querySelector({sel}).click()")).await?;
                    }
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.wait_ready().await;
                let out =
                    VmOutput::text(format!("clicked {selector}\n{}{}", s.summary().await?, s.frames_summary().await));
                Ok(with_passkey_request(s, out).await)
            }
            BrowserAction::Type { selector, text, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                s.focus_field(&selector, &f).await?;
                s.insert_text(&f, &text).await?;
                Ok(VmOutput::text(format!("typed {} characters into {selector}", text.chars().count())))
            }
            BrowserAction::Press { key, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                s.press(&f, &key).await?;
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
            BrowserAction::GetText { selector, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                let js = match &selector {
                    Some(sel) => format!("(document.querySelector({})||{{}}).innerText ?? null", sel_js(sel)),
                    None => "document.body ? document.body.innerText : ''".into(),
                };
                let v = s.eval_in(&f, &js).await?;
                let text = v.as_str().ok_or_else(|| anyhow::anyhow!("no element matches {:?}", selector))?;
                Ok(VmOutput::text(clip(text)))
            }
            BrowserAction::Eval { script, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                let v = s.eval_in(&f, &script).await?;
                Ok(VmOutput::text(clip(&serde_json::to_string_pretty(&v)?)))
            }
            BrowserAction::Back => {
                s.back().await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.wait_ready().await;
                let out = VmOutput::text(format!("{}{}", s.summary().await?, s.frames_summary().await));
                Ok(with_passkey_request(s, out).await)
            }
            BrowserAction::Fill { selector, text, sites, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                let urls = s.chain_urls(&f).await?;
                check_chain(&urls, &sites)?;
                s.focus_field(&selector, &f).await?;
                s.insert_text(&f, &text).await?;
                // A page or frame that navigated away while the text was typed got part of it.
                let after = s.chain_urls(&f).await?;
                for (before, after) in urls.iter().zip(&after) {
                    if url_host(after) != url_host(before) {
                        anyhow::bail!(
                            "the {} left {} while the secret was typed",
                            if f.hops.is_empty() { "page" } else { "frame" },
                            url_host(before).unwrap_or_default()
                        );
                    }
                }
                Ok(VmOutput::text(format!("filled {selector}")))
            }
            BrowserAction::PasskeyRequest { wait_ms } => {
                let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms.unwrap_or(0).min(30_000));
                let pending = loop {
                    let r = s.passkey_pending().await?;
                    if r.is_some() || tokio::time::Instant::now() >= deadline {
                        break r;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                };
                let script = s.eval("!!window[Symbol.for('gx.passkeys')]").await? == true;
                let top_url = s.top_url().await?;
                let (frame, request) = pending.unwrap_or((None, Value::Null));
                let (url, blocked) = match &frame {
                    Some(f) => {
                        let kind = request["kind"].as_str().unwrap_or("get").to_string();
                        (s.url_of(f).await?, s.passkey_blocked(f, &kind).await?)
                    }
                    None => (top_url.clone(), None),
                };
                Ok(VmOutput {
                    text: String::new(),
                    data: Some(json!({
                        "url": url, "top_url": top_url, "frame": frame, "blocked": blocked,
                        "request": request, "script": script,
                    })),
                    ..Default::default()
                })
            }
            BrowserAction::PasskeyRespond { response, error, frame } => {
                let js = match (response, error) {
                    (Some(r), _) => format!("(b => b ? b.respond({r}) : 'none')(window[Symbol.for('gx.passkeys')])"),
                    (None, e) => format!(
                        "(b => b ? b.fail({}) : 'none')(window[Symbol.for('gx.passkeys')])",
                        serde_json::to_string(e.as_deref().unwrap_or("NotAllowedError"))?
                    ),
                };
                let answered = match &frame {
                    Some(f) if s.kind == Kind::Firefox => remote_to_json(&s.eval_raw(f, &js).await?),
                    Some(_) => anyhow::bail!("only Firefox answers passkey requests from frames"),
                    None => s.eval(&js).await?,
                };
                if answered != "ok" {
                    anyhow::bail!("the page is no longer waiting for a passkey");
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                s.wait_ready().await;
                Ok(VmOutput::text(s.summary().await?))
            }
        }
    }
}

/// Refuses unless the page and every frame down to the field (`urls`, the page first)
/// are on one of the sites (none means any page). A page around a frame could take the
/// focus while the secret is typed, so it must be one the secret may go to as well.
fn check_chain(urls: &[String], sites: &[String]) -> anyhow::Result<()> {
    if sites.is_empty() {
        return Ok(());
    }
    for (i, url) in urls.iter().enumerate() {
        let what = match (i, urls.len()) {
            (0, 1) => "the page",
            (0, _) => "the page around the frame",
            (i, n) if i + 1 < n => "a frame around the field's frame",
            _ => "the frame",
        };
        let host = url_host(url).ok_or_else(|| anyhow::anyhow!("{what} is not on a website ({url})"))?;
        if !sites.iter().any(|site| site_matches(&host, site)) {
            anyhow::bail!("{what} is on {host}, which is not a site of this credential ({})", sites.join(", "));
        }
    }
    Ok(())
}

/// The scheme, host and port of a URL, for telling whether two are the same origin.
fn vault_origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    format!("{}://{}", scheme.to_ascii_lowercase(), auth.to_ascii_lowercase())
}

/// Whether an iframe's `allow` attribute lets its frame use `feature`.
fn allows(allow: &str, feature: &str) -> bool {
    allow.split(';').any(|d| {
        let mut words = d.split_whitespace();
        words.next() == Some(feature) && !words.any(|w| w == "'none'")
    })
}

/// Notes in the output's data when the page now waits on a passkey request, so the
/// control plane can tell the agent.
async fn with_passkey_request(s: &mut Session, mut out: VmOutput) -> VmOutput {
    if let Ok(Some((_, req))) = s.passkey_pending().await {
        out.data = Some(json!({ "passkey_request": req }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_path_ends_on_target() {
        for _ in 0..500 {
            let to = (rnd(0.0, 1280.0).round(), rnd(0.0, 800.0).round());
            let size = rnd(5.0, 300.0);
            let path = mouse_path((rnd(0.0, 1280.0), rnd(0.0, 800.0)), to, size, (1280.0, 800.0));
            let last = path.last().unwrap();
            assert_eq!((last.0, last.1), to);
            assert!(path.iter().map(|p| p.2).sum::<u64>() <= 2200);
            for w in path.windows(2) {
                assert!(w[1].2 >= 1);
                assert!((w[0].0, w[0].1) != (w[1].0, w[1].1) || w[1] == *last);
            }
            for p in &path {
                assert!(p.0 >= 0.0 && p.0 <= 1280.0 && p.1 >= 0.0 && p.1 <= 800.0, "{p:?}");
            }
        }
    }

    #[test]
    fn mouse_path_is_slower_for_far_small_targets() {
        let time = |to: (f64, f64), size: f64| -> u64 {
            (0..200)
                .map(|_| mouse_path((100.0, 100.0), to, size, (1280.0, 800.0)).iter().map(|p| p.2).sum::<u64>())
                .sum()
        };
        assert!(time((1100.0, 700.0), 10.0) > time((150.0, 120.0), 200.0));
    }

    /// The typed characters, in order, from a timeline.
    fn typed(t: &[(u64, KeyEvent)]) -> String {
        t.iter()
            .filter_map(|e| match e.1 {
                KeyEvent::Down(c) => Some(c),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn key_timeline_is_well_formed() {
        for text in ["Hello, World! It's 42°C.", "aaa abab\tPassw0rd!@#", "안녕하세요 Genesis X", "AB\ncD"] {
            for _ in 0..200 {
                let t = key_timeline(text);
                assert_eq!(typed(&t), text);
                assert!(t.windows(2).all(|w| w[0].0 <= w[1].0));
                let mut held: Vec<char> = Vec::new();
                let mut shift = false;
                for &(_, e) in &t {
                    match e {
                        KeyEvent::ShiftDown => {
                            assert!(!shift);
                            shift = true;
                        }
                        KeyEvent::ShiftUp => {
                            assert!(shift);
                            shift = false;
                        }
                        KeyEvent::Down(c) => {
                            assert_eq!(shift, needs_shift(c), "{text:?} {c:?}");
                            assert!(!held.contains(&c), "{c:?} pressed while held");
                            held.push(c);
                        }
                        KeyEvent::Up(c) => {
                            let i = held.iter().position(|&h| h == c).expect("up before down");
                            held.remove(i);
                        }
                    }
                }
                assert!(held.is_empty() && !shift);
            }
        }
    }

    #[test]
    fn keys_sometimes_overlap() {
        let overlapped = (0..50).any(|_| {
            let mut held = 0;
            key_timeline("the quick brown fox jumps over the lazy dog").iter().any(|e| {
                match e.1 {
                    KeyEvent::Down(_) => held += 1,
                    KeyEvent::Up(_) => held -= 1,
                    _ => {}
                }
                held > 1
            })
        });
        assert!(overlapped);
    }

    #[test]
    fn long_text_is_typed_faster() {
        let end = |t: &str| key_timeline(t).last().unwrap().0;
        assert!(end("hello") >= 200);
        assert!(end(&"a".repeat(5000)) <= 30_000);
        assert_eq!(typed(&key_timeline("a\r\nb")), "a\nb");
    }

    #[test]
    fn secrets_go_only_where_every_frame_is_a_site() {
        let sites = vec!["example.com".to_string()];
        let urls = |u: &[&str]| u.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(check_chain(&urls(&["https://www.example.com/login"]), &sites).is_ok());
        assert!(check_chain(&urls(&["https://www.example.com/", "https://auth.example.com/frame"]), &sites).is_ok());
        let e = check_chain(&urls(&["https://evil.io/", "https://auth.example.com/frame"]), &sites).unwrap_err();
        assert!(e.to_string().starts_with("the page around the frame is on evil.io"), "{e}");
        let e = check_chain(&urls(&["https://example.com/", "https://evil.io/frame"]), &sites).unwrap_err();
        assert!(e.to_string().starts_with("the frame is on evil.io"), "{e}");
        assert!(check_chain(&urls(&["https://example.com/", "about:blank"]), &sites).is_err());
        assert!(check_chain(&urls(&["https://evil.io/"]), &[]).is_ok());
    }

    #[test]
    fn iframe_allow_attribute() {
        assert!(allows("publickey-credentials-get", "publickey-credentials-get"));
        assert!(allows("camera; publickey-credentials-get *", "publickey-credentials-get"));
        assert!(!allows("publickey-credentials-get 'none'", "publickey-credentials-get"));
        assert!(!allows("publickey-credentials-create", "publickey-credentials-get"));
        assert!(!allows("", "publickey-credentials-get"));
        assert_eq!(vault_origin("https://A.example.com:8443/x?y"), "https://a.example.com:8443");
    }

    #[test]
    fn scrolls_only_what_is_out_of_view() {
        let t = |top: f64, height: f64| Target { left: 100.0, top, width: 100.0, height, vw: 1280.0, vh: 800.0 };
        assert_eq!(scroll_needed(&t(300.0, 40.0)), 0.0);
        assert!(scroll_needed(&t(1500.0, 40.0)) > 0.0);
        assert!(scroll_needed(&t(-400.0, 40.0)) < 0.0);
        assert!(scroll_needed(&t(10.0, 40.0)) < 0.0);
        assert_eq!(scroll_needed(&t(-500.0, 3000.0)), 0.0);
        assert!(scroll_needed(&t(700.0, 3000.0)) > 0.0);
    }
}
