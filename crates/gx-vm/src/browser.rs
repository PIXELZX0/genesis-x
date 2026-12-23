//! Browser automation for the browser tool. Firefox (the images' browser) is driven
//! over WebDriver BiDi; Chromium, which some hosts have instead, over the Chrome
//! DevTools Protocol. Either is launched on demand inside the VM; when an X display
//! exists it runs headful so the user can watch it through the desktop (VNC) view.
//!
//! An agent works from snapshots of the page (`page.js`): its text and its controls, each
//! with a ref such as `e12` that later actions take in place of a CSS selector. What an
//! action changes comes back with its result, so most steps need no second look.
mod keys;
mod wire;

use gx_proto::vm::{site_matches, url_host, BrowserAction, Image, Spot, VmOutput};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use tokio::sync::Mutex;
use wire::{Dialog, Disconnected, Socket, TabGone, Wire};

const DEBUG_PORT: u16 = 9222;
const MAX_TEXT: usize = 15_000;
/// Bytes of a snapshot, of the one a page load returns, and of what an action changed. All
/// stay below what the control plane would cut the middle out of.
const MAX_SNAPSHOT: usize = 14_000;
const MAX_PAGE: usize = 8_000;
const MAX_CHANGES: usize = 4_000;
/// The longest a page load is waited for.
const LOAD: Duration = Duration::from_secs(15);
/// The longest a `wait` lasts, in milliseconds.
const MAX_WAIT: u64 = 60_000;
/// Bytes of the console or of the requests in one result.
const MAX_LOG: usize = 6_000;
/// The world of the page scripts run in (see `page.js`).
const WORLD: &str = "gx";
const PAGE_JS: &str = include_str!("browser/page.js");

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
/// A page's second dialog in a row would come with a "don't let this page prompt" box,
/// which WebDriver BiDi neither tells of nor can close, so the page would hang for good.
/// Files can be put into file fields only with createInChild. The terms-of-use notice
/// covers the whole window, and until someone clicks it no tab can be switched to.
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
user_pref("dom.successive_dialog_time_limit", 0);
user_pref("dom.file.createInChild", true);
user_pref("browser.preonboarding.enabled", false);
user_pref("termsofuse.bypassNotification", true);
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
    wire: Wire,
    kind: Kind,
    /// The tab actions go to: a BiDi browsing context, or a CDP target.
    context: String,
    tabs: Vec<Tab>,
    next_tab: u32,
    /// CDP: the session each tab is spoken to in.
    cdp: HashMap<String, String>,
    /// Where the mouse pointer is in the viewport, so the next move starts there.
    mouse: (f64, f64),
    /// No display: the page size is set on the tab, not by the window.
    headless: bool,
    /// The number the next new element in a snapshot gets, and where the ones given are.
    next_ref: u64,
    homes: Vec<Home>,
    /// The frames the last look at the page found.
    frames: Vec<Frame>,
    /// The page as the agent last saw it: which document, and its lines.
    seen: Option<(String, Vec<String>)>,
    /// What the action under way did, once it did something.
    doing: String,
}

/// A tab, by the short name it keeps while it is open.
struct Tab {
    id: u32,
    context: String,
    url: String,
}

/// The refs handed out in one look at a document, and where that document is.
struct Home {
    refs: std::ops::Range<u64>,
    tab: String,
    frame: Frame,
}

/// One step from a document into one of its iframes.
#[derive(Clone, PartialEq)]
struct Hop {
    /// What finds the iframe element in the document around it (a selector or ref), as a
    /// JSON string.
    selector: String,
    /// The iframe's own browsing context.
    context: String,
}

/// Where an action runs: the page itself (no hops), or a frame reached through them.
#[derive(Clone, Default, PartialEq)]
struct Frame {
    hops: Vec<Hop>,
}

/// Most frames a passkey request is looked for in.
const MAX_FRAMES: usize = 40;
/// Most frames a snapshot reads, how deep it goes, and the lines it takes of each.
const SNAPSHOT_FRAMES: usize = 12;
const FRAME_DEPTH: usize = 3;
const FRAME_LINES: usize = 200;

/// A line of a snapshot.
struct Line {
    text: String,
    /// It is in the part of the page on screen.
    on_screen: bool,
    /// It has something to click or type into.
    control: bool,
}

/// A look at a page: its lines, frames included.
struct Look {
    /// Which document it is, for telling whether a later look is at the same one.
    doc: String,
    lines: Vec<Line>,
}

/// How a mouse button is pressed.
struct Press {
    button: u8,
    count: u32,
    modifiers: Vec<keys::Key>,
}

impl Default for Press {
    fn default() -> Self {
        Self { button: 0, count: 1, modifiers: Vec::new() }
    }
}

/// One step of the mouse, in the page's viewport.
#[derive(Clone, Copy)]
enum Mouse {
    Move(f64, f64, u64),
    Pause(u64),
    Down(u8),
    Up(u8),
}

/// An element on screen: its box and the viewport's size, in CSS pixels.
struct Target {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    vw: f64,
    vh: f64,
    /// Whether the page can scroll up, and down.
    up: bool,
    down: bool,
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
    let need = t.top + t.height / 2.0 - t.vh / 2.0;
    // At the page's own edge there is no more room to give it.
    if t.top >= 0.0 && bottom <= t.vh && !(if need < 0.0 { t.up } else { t.down }) {
        return 0.0;
    }
    need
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

/// Whether an error says the browser is gone, the tab is, or a dialog holds the page.
fn is_disconnect(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Disconnected>())
}

fn is_tab_gone(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<TabGone>())
}

fn is_dialog(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<Dialog>())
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

/// A selector as given, or the ref in it: `e12`, also written `@e12`, `[e12]`, `ref=e12`.
fn target(s: &str) -> &str {
    let t = s.trim();
    let r = t.trim_start_matches('[').trim_end_matches(']').trim_start_matches('@').trim_start_matches("ref=");
    if ref_number(r).is_some() {
        r
    } else {
        t
    }
}

fn ref_number(t: &str) -> Option<u64> {
    t.strip_prefix('e').filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse().ok())
}

/// Nothing is there for a selector or ref.
fn missing(t: &str) -> anyhow::Error {
    if ref_number(t).is_some() {
        anyhow::anyhow!("{t} is not on the page any more: it went away, or the page changed since. Take a new snapshot")
    } else {
        anyhow::anyhow!("no element matches {t:?}; take a snapshot to see what is on the page")
    }
}

fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// Whether an address is the one waited for: it contains `want`, or matches it whole when
/// that has a `*`, which stands for anything.
fn url_matches(url: &str, want: &str) -> bool {
    if !want.contains('*') {
        return url.contains(want);
    }
    let parts: Vec<&str> = want.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    let Some(mut rest) = url.strip_prefix(first) else { return false };
    for p in &parts[1..parts.len() - 1] {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

/// An address as people type it, with the scheme it needs.
fn full_url(url: &str) -> String {
    let u = url.trim();
    let scheme = u.split_once(':').map(|(s, _)| s).unwrap_or("");
    let known = u.contains("://") || matches!(scheme, "about" | "data" | "javascript" | "blob" | "view-source");
    if known || u.is_empty() {
        return u.to_string();
    }
    let host = u.split(['/', ':']).next().unwrap_or("");
    let local = host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok();
    format!("{}://{u}", if local { "http" } else { "https" })
}

/// A line without what changes as the focus moves, for telling lines apart.
fn plain(line: &str) -> String {
    line.trim_start().replace(", focused]", "]").replace(" [focused]", "")
}

/// The lines that are in `now` and were not `before`, and how many are gone.
fn changes<'a>(before: &[String], now: &'a [Line]) -> (Vec<&'a Line>, usize) {
    let mut old: HashMap<String, usize> = HashMap::new();
    for l in before {
        *old.entry(plain(l)).or_default() += 1;
    }
    let mut new = Vec::new();
    for l in now {
        match old.get_mut(&plain(&l.text)) {
            Some(n) if *n > 0 => *n -= 1,
            _ => new.push(l),
        }
    }
    (new, old.values().sum())
}

/// As many whole lines as fit in `max` bytes, and how many that is.
fn fit<'a>(lines: impl Iterator<Item = &'a str>, max: usize) -> (String, usize) {
    let (mut out, mut n) = (String::new(), 0);
    for l in lines {
        if out.len() + l.len() + 1 > max && n > 0 {
            break;
        }
        out.push('\n');
        out.push_str(l);
        n += 1;
    }
    (out, n)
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

    fn new(child: Option<tokio::process::Child>, ws: Socket, kind: Kind, headless: bool) -> Self {
        Self {
            _child: child,
            wire: Wire::new(ws),
            kind,
            context: String::new(),
            tabs: Vec::new(),
            next_tab: 1,
            cdp: HashMap::new(),
            mouse: start_mouse(),
            headless,
            next_ref: 1,
            homes: Vec::new(),
            frames: Vec::new(),
            seen: None,
            doing: String::new(),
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

    async fn firefox_session(child: Option<tokio::process::Child>, ws: Socket, headless: bool) -> anyhow::Result<Self> {
        let mut s = Self::new(child, ws, Kind::Firefox, headless);
        // Firefox would close a page's dialogs with Cancel as they open, and nobody would
        // know: they stay, for `wire` or the agent to answer.
        let prompts = json!({
            "alert": "ignore", "beforeUnload": "accept", "confirm": "ignore", "prompt": "ignore", "default": "ignore",
        });
        let wanted = json!({ "capabilities": { "alwaysMatch": { "unhandledPromptBehavior": prompts } } });
        if let Err(e) = s.call("session.new", wanted).await {
            if is_disconnect(&e)
                || e.to_string().to_ascii_lowercase().contains("session") && e.to_string().contains("maximum")
            {
                return Err(e);
            }
            tracing::warn!("this Firefox does not take prompt handling: {e:#}");
            s.call("session.new", json!({ "capabilities": {} })).await?;
        }
        if let Err(e) = s.call("script.addPreloadScript", json!({ "functionDeclaration": preload(false) })).await {
            tracing::warn!("cannot install the page script: {e:#}");
        }
        // One by one: an older Firefox refuses the ones it does not know.
        for event in [
            "browsingContext.userPromptOpened",
            "browsingContext.userPromptClosed",
            "browsingContext.navigationStarted",
            "browsingContext.navigationCommitted",
            "browsingContext.domContentLoaded",
            "browsingContext.load",
            "browsingContext.navigationAborted",
            "browsingContext.navigationFailed",
            "browsingContext.fragmentNavigated",
            "browsingContext.contextDestroyed",
            "browsingContext.downloadWillBegin",
            "browsingContext.downloadEnd",
            "log.entryAdded",
            "network.responseCompleted",
            "network.fetchError",
        ] {
            if let Err(e) = s.call("session.subscribe", json!({ "events": [event] })).await {
                tracing::debug!("no {event} events: {e:#}");
            }
        }
        s.ensure_tab().await?;
        Ok(s)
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
        let version: Value = http.get(format!("{}/json/version", base())).send().await?.json().await?;
        let url = version["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Chromium gave no address to connect to"))?;
        let (ws, _) = tokio_tungstenite::connect_async(url).await?;
        let mut s = Self::new(child, ws, Kind::Chromium, display.is_none());
        if let Some(home) = std::env::var_os("HOME") {
            let dir = std::path::Path::new(&home).join("Downloads");
            let params = json!({ "behavior": "allow", "downloadPath": dir, "eventsEnabled": true });
            if let Err(e) = s.call("Browser.setDownloadBehavior", params).await {
                tracing::warn!("cannot set where downloads go: {e:#}");
            }
        }
        s.ensure_tab().await?;
        Ok(s)
    }

    /// The CDP session of a tab, made and set up when it has none.
    async fn attach(&mut self, tab: &str) -> anyhow::Result<()> {
        if self.kind != Kind::Chromium || self.cdp.contains_key(tab) {
            return Ok(());
        }
        let r = self.call("Target.attachToTarget", json!({ "targetId": tab, "flatten": true })).await?;
        let id = r["sessionId"].as_str().ok_or_else(|| anyhow::anyhow!("cannot attach to the tab"))?;
        self.cdp.insert(tab.to_string(), id.to_string());
        // Chromium runs scripts on new documents only for sessions with Page enabled.
        // Its frames on other sites run in other processes, out of this session's reach,
        // so the authenticator stays in the page itself.
        let current = std::mem::replace(&mut self.context, tab.to_string());
        let source = format!("({})();", preload(true));
        for (method, params) in [
            ("Page.enable", json!({})),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source })),
            ("Network.enable", json!({})),
        ] {
            if let Err(e) = self.call(method, params).await {
                tracing::warn!("cannot set up the tab: {e:#}");
            }
        }
        self.context = current;
        Ok(())
    }

    /// One command, CDP or BiDi. Over CDP it goes to the current tab, but for those that
    /// are the browser's own.
    async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        self.wire.call(self.message(method, params), false).await
    }

    fn message(&self, method: &str, params: Value) -> Value {
        let mut msg = json!({ "method": method, "params": params });
        if self.kind == Kind::Chromium && !method.starts_with("Target.") && !method.starts_with("Browser.") {
            msg["sessionId"] = json!(self.cdp.get(&self.context));
        }
        msg
    }

    // --- Tabs

    /// The open tabs as the browser has them: context and address.
    async fn contexts(&mut self) -> anyhow::Result<Vec<(String, String)>> {
        let pair = |id: &Value, url: &Value| Some((id.as_str()?.to_string(), url.as_str().unwrap_or("").to_string()));
        if self.kind == Kind::Firefox {
            let tree = self.call("browsingContext.getTree", json!({ "maxDepth": 0 })).await?;
            return Ok(tree["contexts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| pair(&c["context"], &c["url"]))
                .collect());
        }
        let all = self.call("Target.getTargets", json!({})).await?;
        let pages = all["targetInfos"].as_array().into_iter().flatten().filter(|t| t["type"] == "page");
        Ok(pages.filter_map(|t| pair(&t["targetId"], &t["url"])).collect())
    }

    /// Brings the list of tabs up to date; gives the contexts of the ones that are new.
    async fn sync_tabs(&mut self) -> anyhow::Result<Vec<String>> {
        let now = self.contexts().await?;
        self.tabs.retain(|t| now.iter().any(|(c, _)| *c == t.context));
        self.cdp.retain(|t, _| now.iter().any(|(c, _)| c == t));
        let mut new = Vec::new();
        for (context, url) in now {
            match self.tabs.iter_mut().find(|t| t.context == context) {
                Some(t) => t.url = url,
                None => {
                    self.tabs.push(Tab { id: self.next_tab, context: context.clone(), url });
                    self.next_tab += 1;
                    new.push(context);
                }
            }
        }
        Ok(new)
    }

    fn tab_name(&self, context: &str) -> String {
        self.tabs.iter().find(|t| t.context == context).map_or_else(|| "?".into(), |t| format!("t{}", t.id))
    }

    /// The tab a `tab` argument names: t2, or 2.
    fn tab(&self, name: &str) -> anyhow::Result<String> {
        let n = name.trim().trim_start_matches(['t', 'T']).parse::<u32>().ok();
        self.tabs.iter().find(|t| Some(t.id) == n).map(|t| t.context.clone()).ok_or_else(|| {
            let open: Vec<String> = self.tabs.iter().map(|t| format!("t{}", t.id)).collect();
            anyhow::anyhow!("no tab {name:?} is open. Open: {}", open.join(", "))
        })
    }

    /// Makes a tab the one actions go to, and shows it.
    async fn use_tab(&mut self, context: String) -> anyhow::Result<()> {
        self.attach(&context).await?;
        self.context = context;
        self.seen = None;
        self.frames.clear();
        if self.kind == Kind::Chromium {
            self.call("Page.bringToFront", json!({})).await?;
        } else if self.eval("document.visibilityState").await? != "visible" {
            // It shows the tab at once, then waits for the window to be the active one, which
            // without a window manager, or with another app in front, never comes.
            let show = self.call("browsingContext.activate", json!({ "context": self.context }));
            if let Ok(Err(e)) = tokio::time::timeout(Duration::from_secs(1), show).await {
                if is_disconnect(&e) || is_tab_gone(&e) || is_dialog(&e) {
                    return Err(e);
                }
                tracing::warn!("cannot show the tab: {e:#}");
            }
        }
        // Headless Firefox ignores --window-size here, so the page gets the size
        // Chromium's window had; with a display, the window size sets it.
        if self.headless && self.kind == Kind::Firefox {
            let viewport = json!({ "context": self.context, "viewport": { "width": 1280, "height": 800 } });
            self.call("browsingContext.setViewport", viewport).await?;
        }
        Ok(())
    }

    async fn new_tab(&mut self) -> anyhow::Result<()> {
        let (method, params, id) = if self.kind == Kind::Firefox {
            ("browsingContext.create", json!({ "type": "tab", "background": true }), "context")
        } else {
            ("Target.createTarget", json!({ "url": "about:blank" }), "targetId")
        };
        let r = self.call(method, params).await?;
        let context = r[id].as_str().ok_or_else(|| anyhow::anyhow!("cannot open a browser tab"))?.to_string();
        self.sync_tabs().await?;
        self.use_tab(context).await
    }

    /// Makes sure the current tab is open, else goes on in another one. Tells what the
    /// agent should know: its tab is gone, or others opened by themselves.
    async fn ensure_tab(&mut self) -> anyhow::Result<Option<String>> {
        let first = self.context.is_empty();
        let new = self.sync_tabs().await?;
        if self.tabs.iter().any(|t| t.context == self.context) {
            let names: Vec<String> = self
                .tabs
                .iter()
                .filter(|t| new.contains(&t.context))
                .map(|t| format!("t{} ({})", t.id, clip_to(&t.url, 200)))
                .collect();
            return Ok((!names.is_empty())
                .then(|| format!("Opened meanwhile: {}. Use switch_tab to go there.", names.join(", "))));
        }
        match self.tabs.last().map(|t| t.context.clone()) {
            Some(c) => self.use_tab(c).await?,
            None => self.new_tab().await?,
        }
        Ok((!first).then(|| format!("The tab was closed; the current one is now {}.", self.tab_name(&self.context))))
    }

    async fn tab_list(&mut self) -> anyhow::Result<String> {
        self.sync_tabs().await?;
        let tabs: Vec<(u32, String, String)> =
            self.tabs.iter().map(|t| (t.id, t.context.clone(), t.url.clone())).collect();
        let mut out = Vec::new();
        for (id, context, url) in tabs {
            let here = context == self.context;
            let title = if here { self.eval("document.title").await.ok() } else { None };
            let title = title.as_ref().and_then(Value::as_str).filter(|t| !t.is_empty());
            out.push(format!(
                "t{id}{} {}{}",
                if here { " (current)" } else { "" },
                clip_to(&url, 300),
                title.map(|t| format!(" · {t}")).unwrap_or_default()
            ));
        }
        Ok(format!("tabs:\n{}", out.join("\n")))
    }

    // --- Scripts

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

    /// Evaluates in a context (Firefox), in the page's world or in `sandbox`, and gives
    /// the result as BiDi serialized it.
    async fn eval_bidi(&mut self, ctx: &str, expr: &str, sandbox: bool, depth: u32) -> anyhow::Result<Value> {
        let mut at = json!({ "context": ctx });
        if sandbox {
            at["sandbox"] = json!(WORLD);
        }
        let params = json!({
            "expression": expr,
            "target": at,
            "awaitPromise": true,
            "resultOwnership": "none",
            "serializationOptions": { "maxObjectDepth": depth },
        });
        let r = self.call_in(ctx, "script.evaluate", params).await?;
        if r["type"] == "exception" {
            anyhow::bail!("JavaScript error: {}", r["exceptionDetails"]["text"].as_str().unwrap_or("exception"));
        }
        Ok(r["result"].clone())
    }

    /// Evaluates in a frame's page (Firefox) and gives the result as BiDi serialized it.
    async fn eval_raw(&mut self, ctx: &str, expr: &str) -> anyhow::Result<Value> {
        self.eval_bidi(ctx, expr, false, 3).await
    }

    async fn eval_in(&mut self, f: &Frame, expr: &str) -> anyhow::Result<Value> {
        if self.kind == Kind::Firefox {
            let ctx = self.ctx_of(f);
            return Ok(remote_to_json(&self.eval_bidi(&ctx, expr, false, 20).await?));
        }
        self.eval_cdp(expr, None, true).await.map(|r| r["value"].clone())
    }

    async fn eval_cdp(&mut self, expr: &str, world: Option<i64>, by_value: bool) -> anyhow::Result<Value> {
        let mut params = json!({ "expression": expr, "returnByValue": by_value, "awaitPromise": true });
        if let Some(id) = world {
            params["contextId"] = json!(id);
        }
        let r = self.call("Runtime.evaluate", params).await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let msg = ex["exception"]["description"].as_str().or(ex["text"].as_str()).unwrap_or("exception");
            anyhow::bail!("JavaScript error: {msg}");
        }
        Ok(r["result"].clone())
    }

    /// Evaluates in our own world of a document, where `page.js` is `gx`, and gives the
    /// result as the protocol serialized it.
    async fn own_raw(&mut self, f: &Frame, expr: &str, by_value: bool) -> anyhow::Result<Value> {
        if self.kind == Kind::Firefox {
            let ctx = self.ctx_of(f);
            return self.eval_bidi(&ctx, expr, true, 1).await;
        }
        // The same world comes back for the same name, until the document changes.
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let frame = tree["frameTree"]["frame"]["id"].clone();
        let made = self.call("Page.createIsolatedWorld", json!({ "frameId": frame, "worldName": WORLD })).await?;
        self.eval_cdp(expr, made["executionContextId"].as_i64(), by_value).await
    }

    /// Runs a `gx` function that returns something only the protocol can name (a window, an
    /// element); installs `page.js` in the document first when it is not there yet.
    async fn gx_raw(&mut self, f: &Frame, call: &str) -> anyhow::Result<Value> {
        const LOAD_IT: &str = "gx:load";
        let expr = format!("typeof gx === 'undefined' ? '{LOAD_IT}' : {call}");
        let r = self.own_raw(f, &expr, false).await?;
        if r["value"] != LOAD_IT {
            return Ok(r);
        }
        self.own_raw(f, &format!("{PAGE_JS}; true"), true).await?;
        self.own_raw(f, &expr, false).await
    }

    /// Runs a `gx` function in a document and gives its result.
    async fn gx(&mut self, f: &Frame, call: &str) -> anyhow::Result<Value> {
        let r =
            self.gx_raw(f, &format!("(async () => JSON.stringify(await {call}) ?? 'null')()")).await.map_err(|e| {
                if e.to_string().contains("not a valid selector") {
                    anyhow::anyhow!("that is not a valid CSS selector; use a ref (e12) from a snapshot instead")
                } else {
                    e
                }
            })?;
        Ok(serde_json::from_str(r["value"].as_str().unwrap_or("null"))?)
    }

    // --- Waiting

    /// The current tab's name in the events about page loads.
    fn load_key(&self) -> &str {
        match self.kind {
            Kind::Firefox => &self.context,
            Kind::Chromium => self.cdp.get(&self.context).map_or("", String::as_str),
        }
    }

    fn loading(&self) -> bool {
        self.wire.events.lock().unwrap().loading.contains_key(self.load_key())
    }

    /// Whether the page the tab waits for is there although nothing said so: Firefox tells
    /// that it goes back to a page it kept, but not that it arrived.
    async fn arrived(&mut self) -> anyhow::Result<bool> {
        let url = self.wire.events.lock().unwrap().loading.get(self.load_key()).cloned();
        let Some(url) = url.filter(|_| self.kind == Kind::Firefox) else { return Ok(false) };
        if self.eval("location.href").await? != url {
            return Ok(false);
        }
        // The page that loads itself again has the same address, and is still the old one.
        let doc = self.gx(&Frame::default(), "gx.doc()").await?;
        if self.seen.as_ref().is_some_and(|(old, _)| doc == old.as_str()) {
            return Ok(false);
        }
        self.wire.events.lock().unwrap().loading.remove(self.load_key());
        Ok(true)
    }

    async fn wait_ready(&mut self, until: tokio::time::Instant) -> anyhow::Result<()> {
        let mut usable = None;
        loop {
            let now = tokio::time::Instant::now();
            match self.eval("document.readyState").await {
                Ok(v) if v == "complete" && !self.loading() => return Ok(()),
                Ok(v) if v == "complete" && self.arrived().await.unwrap_or(false) => return Ok(()),
                // Its text and controls are there; some picture or ad takes its time.
                Ok(v) if v == "interactive" && !self.loading() => {
                    if now - *usable.get_or_insert(now) > Duration::from_secs(3) {
                        return Ok(());
                    }
                }
                Err(e) if is_disconnect(&e) || is_tab_gone(&e) || is_dialog(&e) => return Err(e),
                _ => usable = None,
            }
            if now >= until {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Waits until what an action began is over: the page it loads, or the changes its
    /// scripts make.
    async fn quiet(&mut self) -> anyhow::Result<()> {
        let until = tokio::time::Instant::now() + LOAD;
        tokio::time::sleep(Duration::from_millis(120)).await;
        for _ in 0..3 {
            self.wait_ready(until).await?;
            match self.gx(&Frame::default(), "gx.settle(200, 1500)").await {
                Err(e) if is_disconnect(&e) || is_tab_gone(&e) || is_dialog(&e) => return Err(e),
                // The page went away under it: another one is loading.
                Err(_) => continue,
                Ok(_) if self.loading() => continue,
                Ok(_) => break,
            }
        }
        Ok(())
    }

    async fn summary(&mut self) -> anyhow::Result<String> {
        let v = self.eval("JSON.stringify({title: document.title, url: location.href})").await?;
        let v: Value = serde_json::from_str(v.as_str().unwrap_or("{}"))?;
        Ok(format!("title: {}\nurl: {}", v["title"].as_str().unwrap_or(""), v["url"].as_str().unwrap_or("")))
    }

    // --- Snapshots

    /// Reads the page, or one element of a frame, with the frames in it.
    async fn look(&mut self, f: &Frame, target: Option<&str>) -> anyhow::Result<Look> {
        let mut frames = Vec::new();
        let look = self.look_in(f.clone(), target.map(str::to_string), 0, &mut frames).await?;
        if target.is_none() && f.hops.is_empty() {
            self.seen = Some((look.doc.clone(), look.lines.iter().map(|l| l.text.clone()).collect()));
        }
        self.frames = frames;
        Ok(look)
    }

    /// Notes where the refs up to `next` that a document just gave out are.
    fn given(&mut self, f: &Frame, next: u64) {
        if next <= self.next_ref {
            return;
        }
        if self.homes.len() >= 500 {
            self.homes.drain(..100);
        }
        self.homes.push(Home { refs: self.next_ref..next, tab: self.context.clone(), frame: f.clone() });
        self.next_ref = next;
    }

    fn look_in<'a>(
        &'a mut self,
        f: Frame,
        target: Option<String>,
        depth: usize,
        frames: &'a mut Vec<Frame>,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<Look>> {
        Box::pin(async move {
            let from = self.next_ref;
            let of = target.as_deref().map_or("null".into(), js);
            let r = self.gx(&f, &format!("gx.snapshot({from}, {of})")).await?;
            if r["missing"] == true {
                return Err(missing(target.as_deref().unwrap_or("body")));
            }
            self.given(&f, r["next"].as_u64().unwrap_or(from));
            let mut lines = Vec::new();
            for l in r["lines"].as_array().into_iter().flatten() {
                let text = l["l"].as_str().unwrap_or("").to_string();
                let on_screen = l["v"] == true;
                let inner = l["f"].as_str().filter(|_| self.kind == Kind::Firefox && depth < FRAME_DEPTH);
                let Some(frame_ref) = inner.filter(|_| frames.len() < SNAPSHOT_FRAMES) else {
                    lines.push(Line { text, on_screen, control: l["c"] == true });
                    continue;
                };
                // A frame that cannot be read (still loading, gone) stays one line.
                let read = match self.hop(&f, frame_ref).await {
                    Ok(sub) => {
                        frames.push(sub.clone());
                        let url = match self.url_of(&self.ctx_of(&sub)).await {
                            Ok(u) => clip_to(&u, 100),
                            Err(_) => String::new(),
                        };
                        self.look_in(sub, None, depth + 1, frames).await.map(|l| (url, l.lines))
                    }
                    Err(e) => Err(e),
                };
                match read {
                    Err(e) if is_disconnect(&e) || is_tab_gone(&e) || is_dialog(&e) => return Err(e),
                    Err(_) => lines.push(Line { text, on_screen, control: false }),
                    Ok((url, inner)) => {
                        let pad = " ".repeat(text.len() - text.trim_start().len() + 2);
                        let more = inner.len().saturating_sub(FRAME_LINES);
                        let end = if inner.is_empty() { "" } else { ":" };
                        lines.push(Line { text: format!("{text} {url}{end}"), on_screen, control: false });
                        lines.extend(inner.into_iter().take(FRAME_LINES).map(|l| Line {
                            text: format!("{pad}{}", l.text),
                            on_screen: on_screen && l.on_screen,
                            control: l.control,
                        }));
                        if more > 0 {
                            let text =
                                format!("{pad}… {more} more lines in this frame: snapshot with frame {frame_ref}");
                            lines.push(Line { text, on_screen, control: false });
                        }
                    }
                }
            }
            Ok(Look { doc: r["doc"].as_str().unwrap_or("").to_string(), lines })
        })
    }

    /// The page's title and address, how far it is scrolled, and the other tabs.
    async fn head(&mut self) -> anyhow::Result<String> {
        let mut s = self.summary().await?;
        let v = self.gx(&Frame::default(), "gx.view()").await.unwrap_or_default();
        if v["max"].as_f64().unwrap_or(0.0) > 0.0 {
            s.push_str(&format!("\nscrolled: {} of {} px", v["y"], v["max"]));
        }
        if self.tabs.len() > 1 {
            s.push_str(&format!("\ntab: {} ({} open)", self.tab_name(&self.context), self.tabs.len()));
        }
        Ok(s)
    }

    /// The page after a load: all of it when it is short, else what is on screen.
    fn whole(look: &Look) -> String {
        if look.lines.is_empty() {
            return "\nThe page shows no text or controls; take a screenshot to see it.".into();
        }
        let total: usize = look.lines.iter().map(|l| l.text.len() + 1).sum();
        if total <= MAX_PAGE {
            return format!("\npage:{}", fit(look.lines.iter().map(|l| l.text.as_str()), MAX_PAGE + 1).0);
        }
        let on_screen = || look.lines.iter().filter(|l| l.on_screen).map(|l| l.text.as_str());
        let (text, n) = fit(on_screen(), MAX_PAGE);
        let of = if n < on_screen().count() { "part of what is on screen" } else { "what is on screen" };
        format!(
            "\npage ({of}, {n} of {} lines; snapshot gives the rest, by offset or with query or selector to narrow it):{text}",
            look.lines.len()
        )
    }

    /// The result of an action that may have changed the page: what it did, where the
    /// browser is now, and what is new on the page.
    async fn report(&mut self, what: String) -> anyhow::Result<VmOutput> {
        self.report_of(what, false).await
    }

    /// The result of scrolling: what is on screen now, when the page is too long for the
    /// agent to have seen all of it.
    async fn report_screen(&mut self, what: String) -> anyhow::Result<VmOutput> {
        self.report_of(what, true).await
    }

    async fn report_of(&mut self, what: String, on_screen: bool) -> anyhow::Result<VmOutput> {
        self.quiet().await?;
        let mut out = what;
        let opened = self.sync_tabs().await?;
        if !self.tabs.iter().any(|t| t.context == self.context) {
            return Err(TabGone.into());
        }
        if let Some(tab) = opened.last() {
            let from = self.tab_name(&self.context);
            self.use_tab(tab.clone()).await?;
            self.quiet().await?;
            out.push_str(&format!(
                "\nThat opened tab {}, now the current one; switch_tab {from} goes back.",
                self.tab_name(&self.context)
            ));
        }
        let before = self.seen.take();
        out.push_str(&format!("\n{}", self.head().await?));
        match self.look(&Frame::default(), None).await {
            Ok(look) if on_screen && look.lines.iter().map(|l| l.text.len() + 1).sum::<usize>() > MAX_PAGE => {
                let (text, n) = fit(look.lines.iter().filter(|l| l.on_screen).map(|l| l.text.as_str()), MAX_PAGE);
                let of = look.lines.len();
                out.push_str(&format!("\non screen now ({n} of the page's {of} lines):{text}"));
            }
            Ok(look) => out.push_str(&match before {
                Some((doc, lines)) if doc == look.doc => {
                    let (new, gone) = changes(&lines, &look.lines);
                    let (text, n) = fit(new.iter().map(|l| l.text.as_str()), MAX_CHANGES);
                    let gone = match gone {
                        0 => String::new(),
                        1 => "\n(1 earlier line is gone or changed)".into(),
                        n => format!("\n({n} earlier lines are gone or changed)"),
                    };
                    match (new.len(), gone.is_empty()) {
                        (0, true) => "\nNothing on the page changed.".to_string(),
                        (0, false) => format!("\nchanged:{gone}"),
                        (all, _) if n < all => {
                            format!("\nnew on the page:{text}\n… {} more new lines; take a snapshot{gone}", all - n)
                        }
                        _ => format!("\nnew on the page:{text}{gone}"),
                    }
                }
                _ => Self::whole(&look),
            }),
            Err(e) if is_disconnect(&e) || is_tab_gone(&e) || is_dialog(&e) => return Err(e),
            Err(e) => out.push_str(&format!("\n(the page cannot be read: {e:#})")),
        }
        Ok(with_passkey_request(self, VmOutput::text(out.trim_start_matches('\n'))).await)
    }

    // --- Going places

    /// Opens an address in the tab; false when it is a file, which is downloaded instead.
    async fn navigate(&mut self, url: &str) -> anyhow::Result<bool> {
        {
            // The console and requests are the new page's from here on.
            let mut e = self.wire.events.lock().unwrap();
            e.console.clear();
            e.requests.clear();
        }
        if self.kind == Kind::Firefox {
            let params = json!({ "context": self.context, "url": url, "wait": "interactive" });
            return match self.call("browsingContext.navigate", params).await {
                Err(e) if !is_disconnect(&e) && !is_tab_gone(&e) && !is_dialog(&e) => {
                    let msg = e.to_string();
                    self.navigation_failed(msg.strip_prefix("browsingContext.navigate: ").unwrap_or(&msg)).await
                }
                r => r.map(|_| true),
            };
        }
        let r = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(err) = r["errorText"].as_str() {
            return self.navigation_failed(err).await;
        }
        Ok(r["isDownload"] != true)
    }

    /// An address that is a file to download "fails" to load as a page.
    async fn navigation_failed(&mut self, why: &str) -> anyhow::Result<bool> {
        for _ in 0..10 {
            if self.wire.events.lock().unwrap().notices.iter().any(|n| n.contains("ownload")) {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        anyhow::bail!("navigation failed: {why}")
    }

    /// Goes through the tab's history, or loads the page again.
    async fn history(&mut self, delta: i64) -> anyhow::Result<()> {
        if self.kind == Kind::Firefox {
            let params = json!({ "context": self.context, "delta": delta });
            let r = self.call("browsingContext.traverseHistory", params).await;
            return r.map(drop).map_err(|e| {
                if e.to_string().contains("History entry") {
                    anyhow::anyhow!("there is no page to go {} to", if delta < 0 { "back" } else { "forward" })
                } else {
                    e
                }
            });
        }
        let h = self.call("Page.getNavigationHistory", json!({})).await?;
        let to = h["currentIndex"].as_i64().unwrap_or(0) + delta;
        let entry = usize::try_from(to).ok().and_then(|i| h["entries"].get(i)).ok_or_else(|| {
            anyhow::anyhow!("there is no page to go {} to", if delta < 0 { "back" } else { "forward" })
        })?;
        self.call("Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] })).await.map(drop)
    }

    async fn reload(&mut self) -> anyhow::Result<()> {
        if self.kind == Kind::Firefox {
            let params = json!({ "context": self.context, "wait": "interactive" });
            return self.call("browsingContext.reload", params).await.map(drop);
        }
        self.call("Page.reload", json!({})).await.map(drop)
    }

    // --- Typing

    /// Types text into the focused element one key at a time, at a person's pace. Keys
    /// for a field in a frame go to the frame: one on another site runs in its own
    /// process, which keys sent to the tab do not reach.
    async fn insert_text(&mut self, f: &Frame, text: &str) -> anyhow::Result<()> {
        let ctx = self.ctx_of(f);
        let timeline = key_timeline(text);
        let code = |c: char| keys::key(&c.to_string()).map(|k| k.webdriver).unwrap_or_default();
        if self.kind == Kind::Firefox {
            // In chunks, so no one command runs long; each ends with every key up.
            let (mut actions, mut last, mut held) = (Vec::new(), 0u64, 0i32);
            for (at, ev) in timeline {
                if at > last {
                    actions.push(json!({ "type": "pause", "duration": at - last }));
                    last = at;
                }
                let (kind, value) = match ev {
                    KeyEvent::Down(c) => ("keyDown", code(c)),
                    KeyEvent::Up(c) => ("keyUp", code(c)),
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
                    let held = if shift { 8 } else { 0 };
                    if let Some(k) = keys::key(&c.to_string()).filter(|_| c == '\n' || c == '\t') {
                        self.cdp_key(&k, held, down).await?;
                        continue;
                    }
                    let (c, plain) = (c.to_string(), c.to_lowercase().to_string());
                    if down {
                        json!({ "type": "keyDown", "key": c, "text": c, "unmodifiedText": plain, "modifiers": held })
                    } else {
                        json!({ "type": "keyUp", "key": c, "modifiers": held })
                    }
                }
            };
            self.call("Input.dispatchKeyEvent", params).await?;
        }
        Ok(())
    }

    // --- Finding elements

    /// Where the element is in its frame's own viewport, scrolling it into view the instant
    /// way when `jump`.
    async fn measure(&mut self, f: &Frame, sel_js: &str, jump: bool) -> anyhow::Result<Option<Target>> {
        let v = self.gx(f, &format!("gx.measure({sel_js}, {jump})")).await?;
        let Some(a) = v.as_array() else { return Ok(None) };
        let n = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        let (up, down) = (n(6) != 0.0, n(7) != 0.0);
        Ok(Some(Target { left: n(0), top: n(1), width: n(2), height: n(3), vw: n(4), vh: n(5), up, down }))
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
        let Some(t) = self.measure(f, sel_js, false).await? else { return Ok(None) };
        if scroll_needed(&t) != 0.0 || !x_in_view(&t) {
            return self.measure(f, sel_js, true).await;
        }
        Ok(Some(t))
    }

    /// Where the element is in the page's viewport of `view` size, jumped to when `jump`.
    async fn box_in_page(
        &mut self,
        f: &Frame,
        sel_js: &str,
        view: (f64, f64),
        jump: bool,
    ) -> anyhow::Result<Option<Target>> {
        let Some(b) = self.measure(f, sel_js, jump).await? else { return Ok(None) };
        let (ox, oy) = self.frame_offset(f).await?;
        Ok(Some(Target { left: b.left + ox, top: b.top + oy, vw: view.0, vh: view.1, ..b }))
    }

    async fn viewport(&mut self) -> anyhow::Result<(f64, f64)> {
        let v = self.eval("[innerWidth, innerHeight]").await?;
        let n = |i: usize| v.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        Ok((n(0), n(1)))
    }

    /// Where each iframe on the way to the frame starts in its document's viewport.
    async fn hop_origins(&mut self, f: &Frame) -> anyhow::Result<Vec<(f64, f64)>> {
        let mut out = Vec::new();
        for (i, hop) in f.hops.iter().enumerate() {
            let parent = Frame { hops: f.hops[..i].to_vec() };
            let v = self.gx(&parent, &format!("gx.origin({})", hop.selector)).await?;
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

    /// The frame an iframe element of `f` shows.
    async fn hop(&mut self, f: &Frame, iframe: &str) -> anyhow::Result<Frame> {
        let selector = js(iframe);
        let r = self.gx_raw(f, &format!("gx.frame({selector})")).await?;
        let context = match (r["type"].as_str(), r["value"].as_str()) {
            (Some("window"), _) => r["value"]["context"].as_str().unwrap_or("").to_string(),
            (_, Some("not a frame")) => anyhow::bail!("{iframe:?} is not an iframe"),
            (_, Some("none")) => anyhow::bail!("no iframe matches {iframe:?}"),
            _ => String::new(),
        };
        if context.is_empty() {
            anyhow::bail!("the frame {iframe:?} has no document yet");
        }
        let mut sub = f.clone();
        sub.hops.push(Hop { selector, context });
        Ok(sub)
    }

    /// Resolves a `frame` argument (iframe selectors or refs joined by `>>`) to the frame.
    async fn frame(&mut self, spec: Option<&str>) -> anyhow::Result<Frame> {
        let Some(spec) = spec.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(Frame::default()) };
        if self.kind != Kind::Firefox {
            anyhow::bail!("this computer's browser is Chromium, which the browser tool drives in the page only, not in its frames");
        }
        let mut f = Frame::default();
        for (i, part) in spec.split(">>").map(target).enumerate() {
            if part.is_empty() {
                anyhow::bail!("frame {spec:?} has an empty selector");
            }
            if i == 0 {
                f = self.home(part)?.unwrap_or_default();
            }
            f = self.hop(&f, part).await?;
        }
        Ok(f)
    }

    /// The frame a ref was given out in; None for a CSS selector.
    fn home(&self, t: &str) -> anyhow::Result<Option<Frame>> {
        let Some(n) = ref_number(t) else { return Ok(None) };
        let Some(h) = self.homes.iter().find(|h| h.refs.contains(&n)) else { return Err(missing(t)) };
        if h.tab != self.context {
            if self.tabs.iter().any(|x| x.context == h.tab) {
                anyhow::bail!("{t} is in tab {}; use switch_tab to go there first", self.tab_name(&h.tab));
            }
            return Err(missing(t));
        }
        Ok(Some(h.frame.clone()))
    }

    /// Where a `selector` argument is: its frame, and what finds it there. A ref knows its
    /// frame, whatever `frame` says.
    async fn place(&mut self, selector: &str, frame: Option<&str>) -> anyhow::Result<(Frame, String)> {
        let t = target(selector).to_string();
        if t.is_empty() {
            anyhow::bail!("selector is empty; give a ref from a snapshot (e12) or a CSS selector");
        }
        let f = match self.home(&t)? {
            Some(f) => f,
            None => self.frame(frame).await?,
        };
        Ok((f, t))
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

    /// `locate_in` for the page itself.
    async fn locate_top(&mut self, sel_js: &str) -> anyhow::Result<Option<Target>> {
        let top = Frame::default();
        let Some(mut t) = self.measure(&top, sel_js, false).await? else { return Ok(None) };
        // Very far away, people take the scroll bar.
        let need = scroll_needed(&t);
        if t.width >= 1.0 && t.height >= 1.0 && need != 0.0 && need.abs() < t.vh * 8.0 && x_in_view(&t) {
            match self.wheel_into_view(sel_js, t).await? {
                Some(w) => t = w,
                None => return Ok(None),
            }
        }
        if scroll_needed(&t) != 0.0 || !x_in_view(&t) {
            return self.measure(&top, sel_js, true).await;
        }
        Ok(Some(t))
    }

    /// Turns the wheel under the pointer in flicks of a few notches until the
    /// element is in view, it stops moving, or 30 flicks are done; returns where
    /// it last was.
    async fn wheel_into_view(&mut self, sel_js: &str, mut t: Target) -> anyhow::Result<Option<Target>> {
        let top = Frame::default();
        for _ in 0..30 {
            let need = scroll_needed(&t);
            if need == 0.0 {
                break;
            }
            let most = if need.abs() > 1500.0 { rnd(3.0, 9.0) } else { rnd(2.0, 6.0) };
            let notches = ((need.abs() / WHEEL_NOTCH).round().max(1.0)).min(most.floor()) as usize;
            self.wheel(&top, notches, (0.0, WHEEL_NOTCH * need.signum()), (t.vw, t.vh)).await?;
            tokio::time::sleep(Duration::from_millis(human_ms(250.0, 0.4, 100.0, 800.0) as u64)).await;
            let Some(now) = self.measure(&top, sel_js, false).await? else { return Ok(None) };
            let moved = (now.top - t.top).abs() >= 1.0;
            t = now;
            if !moved {
                break;
            }
        }
        Ok(Some(t))
    }

    /// Turns the wheel `notches` times by `delta` pixels at the pointer, which is over
    /// `f` in a page of `view` size.
    async fn wheel(&mut self, f: &Frame, notches: usize, delta: (f64, f64), view: (f64, f64)) -> anyhow::Result<()> {
        let x = self.mouse.0.clamp(1.0, (view.0 - 2.0).max(1.0));
        let y = self.mouse.1.clamp(1.0, (view.1 - 2.0).max(1.0));
        let gaps: Vec<u64> = (0..notches).map(|_| human_ms(45.0, 0.4, 12.0, 160.0) as u64).collect();
        let (dx, dy) = (delta.0 as i64, delta.1 as i64);
        if self.kind == Kind::Firefox {
            let (ox, oy) = self.frame_offset(f).await?;
            let (x, y) = ((x - ox).max(0.0).round() as i64, (y - oy).max(0.0).round() as i64);
            let mut actions = Vec::new();
            for (i, gap) in gaps.into_iter().enumerate() {
                if i > 0 {
                    actions.push(json!({ "type": "pause", "duration": gap }));
                }
                actions.push(
                    json!({ "type": "scroll", "x": x, "y": y, "deltaX": dx, "deltaY": dy, "origin": "viewport" }),
                );
            }
            let ctx = self.ctx_of(f);
            let params = json!({
                "context": ctx,
                "actions": [{ "type": "wheel", "id": "gx-wheel", "actions": actions }],
            });
            return self.call_in(&ctx, "input.performActions", params).await.map(drop);
        }
        for (i, gap) in gaps.into_iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            let params = json!({ "type": "mouseWheel", "x": x.round(), "y": y.round(), "deltaX": dx, "deltaY": dy });
            self.call("Input.dispatchMouseEvent", params).await?;
        }
        Ok(())
    }

    /// A point inside the element that a click there would reach, in the page's viewport
    /// (as `t` is), or what is in the way: something covering it, or empty when it has no
    /// size. In a frame the point must hit each iframe on the way, then the element.
    async fn click_point_in(
        &mut self,
        f: &Frame,
        sel_js: &str,
        t: &Target,
    ) -> anyhow::Result<Result<(f64, f64), String>> {
        let origins = self.hop_origins(f).await?;
        let (ox, oy) = origins.iter().fold((0.0, 0.0), |(x, y), (dx, dy)| (x + dx, y + dy));
        // The page's viewport, as the frame's coordinates have it.
        let bounds = [1.0 - ox, 1.0 - oy, t.vw - 1.0 - ox, t.vh - 1.0 - oy];
        let (fx, fy) = (rnd(0.3, 0.7), rnd(0.3, 0.7));
        let p = self.gx(f, &format!("gx.point({sel_js}, {fx}, {fy}, {})", json!(bounds))).await?;
        let (Some(px), Some(py)) = (p["x"].as_f64(), p["y"].as_f64()) else {
            return Ok(Err(p["cover"].as_str().unwrap_or("").to_string()));
        };
        let (x, y) = (px + ox, py + oy);
        let (mut hx, mut hy) = (x, y);
        for (i, hop) in f.hops.iter().enumerate() {
            let parent = Frame { hops: f.hops[..i].to_vec() };
            if self.gx(&parent, &format!("gx.hits({}, {hx}, {hy})", hop.selector)).await? != true {
                return Ok(Err("something over its frame".into()));
            }
            hx -= origins[i].0;
            hy -= origins[i].1;
        }
        Ok(Ok((x, y)))
    }

    /// The frame that is at a point of the page (Firefox): events sent to the page do not
    /// reach frames on other sites, which run in their own process. Over CDP they do.
    async fn frame_at(&mut self, x: f64, y: f64) -> anyhow::Result<Frame> {
        let (mut f, mut px, mut py) = (Frame::default(), x, y);
        if self.kind != Kind::Firefox {
            return Ok(f);
        }
        for _ in 0..5 {
            let from = self.next_ref;
            let r = self.gx(&f, &format!("gx.frameAt({from}, {px}, {py})")).await?;
            self.given(&f, r["next"].as_u64().unwrap_or(from));
            let Some(iframe) = r["ref"].as_str() else { break };
            let origin = self.gx(&f, &format!("gx.origin({})", js(iframe))).await?;
            px -= origin[0].as_f64().unwrap_or(0.0);
            py -= origin[1].as_f64().unwrap_or(0.0);
            let Ok(sub) = self.hop(&f, iframe).await else { break };
            f = sub;
        }
        Ok(f)
    }

    /// The frame that has the keyboard (Firefox), for the same reason.
    async fn focused_frame(&mut self) -> anyhow::Result<Frame> {
        let mut f = Frame::default();
        if self.kind != Kind::Firefox {
            return Ok(f);
        }
        for _ in 0..5 {
            let from = self.next_ref;
            let r = self.gx(&f, &format!("gx.frameFocused({from})")).await?;
            self.given(&f, r["next"].as_u64().unwrap_or(from));
            let Some(iframe) = r["ref"].as_str() else { break };
            let Ok(sub) = self.hop(&f, iframe).await else { break };
            f = sub;
        }
        Ok(f)
    }

    /// Waits until what was scrolled stands still, and tells how far it is.
    async fn scrolled(&mut self, f: &Frame, down: bool) -> anyhow::Result<f64> {
        let mut last = None;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let at = self.gx(f, &format!("gx.scrolled({down})")).await?["at"].as_f64().unwrap_or(0.0);
            if last == Some(at) {
                break;
            }
            last = Some(at);
        }
        Ok(last.unwrap_or(0.0))
    }

    // --- The mouse

    /// Moves the mouse to (x, y) along a curve and presses there, as a person would; the
    /// page gets real (trusted) mouse events. `size` is the target's smaller side.
    async fn human_click(
        &mut self,
        f: &Frame,
        (x, y): (f64, f64),
        size: f64,
        view: (f64, f64),
        press: &Press,
    ) -> anyhow::Result<()> {
        let mut steps = self.path_to((x, y), size, view);
        steps.push(Mouse::Pause(human_ms(110.0, 0.45, 30.0, 500.0) as u64));
        for i in 0..press.count.clamp(1, 3) {
            if i > 0 {
                steps.push(Mouse::Pause(human_ms(90.0, 0.25, 50.0, 180.0) as u64));
            }
            steps.push(Mouse::Down(press.button));
            steps.push(Mouse::Pause(
                human_ms(95.0, 0.3, 40.0, 250.0).min(if press.count > 1 { 90.0 } else { 250.0 }) as u64
            ));
            steps.push(Mouse::Up(press.button));
        }
        self.hold(f, &press.modifiers, true).await?;
        let done = self.mouse_steps(f, steps, &press.modifiers).await;
        let released = self.hold(f, &press.modifiers, false).await;
        done.and(released)
    }

    fn path_to(&self, to: (f64, f64), size: f64, view: (f64, f64)) -> Vec<Mouse> {
        mouse_path(self.mouse, to, size, view).into_iter().map(|(x, y, ms)| Mouse::Move(x, y, ms)).collect()
    }

    /// Presses modifier keys, or releases them. Over CDP the mouse events carry them.
    async fn hold(&mut self, f: &Frame, mods: &[keys::Key], down: bool) -> anyhow::Result<()> {
        if mods.is_empty() || self.kind != Kind::Firefox {
            return Ok(());
        }
        let kind = if down { "keyDown" } else { "keyUp" };
        let ctx = self.ctx_of(f);
        self.perform_keys(&ctx, mods.iter().map(|k| json!({ "type": kind, "value": k.webdriver })).collect()).await
    }

    /// Does the steps, in the page's viewport. For a frame (Firefox), the pointer moves in
    /// the page until it enters the frame and in the frame from there, and presses in the
    /// frame: one on another site runs in its own process, which events sent to the tab do
    /// not reach.
    async fn mouse_steps(&mut self, f: &Frame, steps: Vec<Mouse>, mods: &[keys::Key]) -> anyhow::Result<()> {
        let end = steps.iter().rev().find_map(|s| match s {
            Mouse::Move(x, y, _) => Some((*x, *y)),
            _ => None,
        });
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
            let leading = steps.iter().take_while(|s| matches!(s, Mouse::Move(x, y, _) if !inside(*x, *y))).count();
            // Something must move or press in the frame: its last point is in it.
            let split = leading.min(steps.len().saturating_sub(1));
            let act = |s: &Mouse, ox: f64, oy: f64| match *s {
                Mouse::Move(x, y, ms) => json!({
                    "type": "pointerMove", "duration": ms, "origin": "viewport",
                    "x": (x - ox).clamp(0.0, fw - 1.0).round() as i64, "y": (y - oy).clamp(0.0, fh - 1.0).round() as i64,
                }),
                Mouse::Pause(ms) => json!({ "type": "pause", "duration": ms }),
                Mouse::Down(b) => json!({ "type": "pointerDown", "button": b }),
                Mouse::Up(b) => json!({ "type": "pointerUp", "button": b }),
            };
            if split > 0 {
                let outer: Vec<Value> = steps[..split]
                    .iter()
                    .map(|s| match *s {
                        Mouse::Move(x, y, ms) => json!({
                            "type": "pointerMove", "duration": ms, "origin": "viewport",
                            "x": x.round() as i64, "y": y.round() as i64,
                        }),
                        _ => act(s, 0.0, 0.0),
                    })
                    .collect();
                let top = self.context.clone();
                self.pointer_actions(&top, outer).await?;
            }
            let inner = steps[split..].iter().map(|s| act(s, ox, oy)).collect();
            let ctx = self.ctx_of(f);
            // The pointer is there even when a dialog the press opened ends the call.
            self.mouse = end.unwrap_or(self.mouse);
            return self.pointer_actions(&ctx, inner).await;
        }
        // Each step at its time from the start, so latency does not pile up.
        let (start, mut at) = (tokio::time::Instant::now(), 0);
        let modifiers = mods.iter().fold(0, |m, k| m | keys::bit(k));
        let name = |b: u8| ["left", "middle", "right"][usize::from(b.min(2))];
        let mask = |b: u8| [1, 4, 2][usize::from(b.min(2))];
        let (mut held, mut clicks) = (None, 0);
        for s in steps {
            match s {
                Mouse::Move(x, y, ms) => {
                    at += ms;
                    tokio::time::sleep_until(start + Duration::from_millis(at)).await;
                    self.mouse = (x, y);
                    let params = json!({
                        "type": "mouseMoved", "x": x, "y": y, "modifiers": modifiers,
                        "button": held.map_or("none", name), "buttons": held.map_or(0, mask),
                    });
                    self.call("Input.dispatchMouseEvent", params).await?;
                }
                Mouse::Pause(ms) => at += ms,
                Mouse::Down(b) | Mouse::Up(b) => {
                    tokio::time::sleep_until(start + Duration::from_millis(at)).await;
                    let down = matches!(s, Mouse::Down(_));
                    if down {
                        clicks += 1;
                    }
                    held = down.then_some(b);
                    let params = json!({
                        "type": if down { "mousePressed" } else { "mouseReleased" },
                        "x": self.mouse.0, "y": self.mouse.1, "modifiers": modifiers,
                        "button": name(b), "buttons": if down { mask(b) } else { 0 }, "clickCount": clicks,
                    });
                    self.call("Input.dispatchMouseEvent", params).await?;
                }
            }
        }
        Ok(())
    }

    /// An action that opened a dialog ended there, with the modifier keys it held still
    /// down: they are let go before the next one.
    async fn let_go(&mut self) -> anyhow::Result<()> {
        if std::mem::take(&mut self.wire.events.lock().unwrap().prompted) {
            self.call("input.releaseActions", json!({ "context": self.context })).await?;
        }
        Ok(())
    }

    async fn pointer_actions(&mut self, ctx: &str, actions: Vec<Value>) -> anyhow::Result<()> {
        self.let_go().await?;
        let params = json!({
            "context": ctx,
            "actions": [{ "type": "pointer", "id": "gx-mouse", "parameters": { "pointerType": "mouse" }, "actions": actions }],
        });
        self.call_in(ctx, "input.performActions", params).await.map(drop)
    }

    /// Where a mouse action goes: its frame, the point in the page's viewport, the smaller
    /// side of what is there, and what to call it. An element is brought into view first;
    /// one the mouse cannot reach gives what is in the way instead of a point.
    async fn aim(&mut self, at: &Spot, frame: Option<&str>) -> anyhow::Result<Aim> {
        self.aim_at(at, frame, true).await
    }

    /// `aim` without bringing the element into view.
    async fn aim_still(&mut self, at: &Spot, frame: Option<&str>) -> anyhow::Result<Aim> {
        self.aim_at(at, frame, false).await
    }

    async fn aim_at(&mut self, at: &Spot, frame: Option<&str>, scroll: bool) -> anyhow::Result<Aim> {
        let view = self.viewport().await?;
        match (&at.selector, at.x, at.y) {
            (Some(sel), _, _) => {
                let (f, t) = self.place(sel, frame).await?;
                let sel = js(&t);
                let name = self.gx(&f, &format!("gx.say({sel})")).await?;
                let name = name.as_str().ok_or_else(|| missing(&t))?.to_string();
                let found = if scroll {
                    self.locate_in(&f, &sel).await?
                } else {
                    self.box_in_page(&f, &sel, view, false).await?
                };
                let mut found = found.ok_or_else(|| missing(&t))?;
                let mut point = self.click_point_in(&f, &sel, &found).await?;
                if scroll && point.is_err() {
                    // It may be out of sight in a scrolling part of the page.
                    if let Some(b) = self.box_in_page(&f, &sel, view, true).await? {
                        found = b;
                        point = self.click_point_in(&f, &sel, &found).await?;
                    }
                }
                Ok(Aim {
                    center: (found.left + found.width / 2.0, found.top + found.height / 2.0),
                    name: format!("{t} ({name})"),
                    size: found.width.min(found.height),
                    view: (found.vw, found.vh),
                    frame: f,
                    target: sel,
                    point,
                })
            }
            (None, Some(x), Some(y)) => {
                if !(0.0..view.0).contains(&x) || !(0.0..view.1).contains(&y) {
                    anyhow::bail!("({x}, {y}) is outside the page's viewport ({} x {})", view.0, view.1);
                }
                let f = self.frame_at(x, y).await?;
                Ok(Aim {
                    name: format!("({x}, {y})"),
                    size: 20.0,
                    view,
                    center: (x, y),
                    frame: f,
                    target: String::new(),
                    point: Ok((x, y)),
                })
            }
            _ => anyhow::bail!(
                "say where: selector (a ref from a snapshot or a CSS selector), or x and y in a screenshot"
            ),
        }
    }

    // --- Keys

    async fn press(&mut self, f: &Frame, combo: &str) -> anyhow::Result<()> {
        let (mods, k) = keys::chord(combo).map_err(anyhow::Error::msg)?;
        let hold = human_ms(90.0, 0.3, 40.0, 250.0) as u64;
        if self.kind == Kind::Firefox {
            let ctx = self.ctx_of(f);
            let mut actions: Vec<Value> =
                mods.iter().map(|m| json!({ "type": "keyDown", "value": m.webdriver })).collect();
            actions.push(json!({ "type": "keyDown", "value": k.webdriver }));
            actions.push(json!({ "type": "pause", "duration": hold }));
            actions.push(json!({ "type": "keyUp", "value": k.webdriver }));
            actions.extend(mods.iter().rev().map(|m| json!({ "type": "keyUp", "value": m.webdriver })));
            return self.perform_keys(&ctx, actions).await;
        }
        let mut held = 0;
        for m in &mods {
            held |= keys::bit(m);
            self.cdp_key(m, held, true).await?;
        }
        self.cdp_key(&k, held, true).await?;
        tokio::time::sleep(Duration::from_millis(hold)).await;
        self.cdp_key(&k, held, false).await?;
        for m in mods.iter().rev() {
            held &= !keys::bit(m);
            self.cdp_key(m, held, false).await?;
        }
        Ok(())
    }

    async fn cdp_key(&mut self, k: &keys::Key, modifiers: u32, down: bool) -> anyhow::Result<()> {
        let mut p = json!({
            "type": if !down { "keyUp" } else if k.text.is_empty() { "rawKeyDown" } else { "keyDown" },
            "key": k.name, "windowsVirtualKeyCode": k.code, "modifiers": modifiers,
        });
        if down {
            p["text"] = json!(k.text);
            // Shortcuts such as select all are the browser's, which synthetic keys do not reach.
            let command = match k.name.as_str() {
                _ if modifiers != 2 => None,
                "a" => Some("selectAll"),
                "c" => Some("copy"),
                "v" => Some("paste"),
                "x" => Some("cut"),
                "z" => Some("undo"),
                "y" => Some("redo"),
                _ => None,
            };
            if let Some(c) = command {
                p["commands"] = json!([c]);
            }
        }
        self.call("Input.dispatchKeyEvent", p).await.map(drop)
    }

    async fn perform_keys(&mut self, ctx: &str, actions: Vec<Value>) -> anyhow::Result<()> {
        self.let_go().await?;
        let params = json!({
            "context": ctx,
            "actions": [{ "type": "key", "id": "gx-keyboard", "actions": actions }],
        });
        self.call_in(ctx, "input.performActions", params).await.map(drop)
    }

    /// A picture of the viewport, or of a box in it (left, top, width, height).
    async fn screenshot(&mut self, clip: Option<[f64; 4]>) -> anyhow::Result<Image> {
        let r = if self.kind == Kind::Firefox {
            let mut params = json!({ "context": self.context });
            if let Some([x, y, w, h]) = clip {
                params["clip"] = json!({ "type": "box", "x": x, "y": y, "width": w, "height": h });
            }
            self.call("browsingContext.captureScreenshot", params).await?
        } else {
            let mut params = json!({ "format": "png" });
            if let Some([x, y, w, h]) = clip {
                let v = self.gx(&Frame::default(), "gx.view()").await?;
                let (sx, sy) = (v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0));
                params["clip"] = json!({ "x": x + sx, "y": y + sy, "width": w, "height": h, "scale": 1 });
            }
            self.call("Page.captureScreenshot", params).await?
        };
        let data = r["data"].as_str().ok_or_else(|| anyhow::anyhow!("no screenshot data"))?.to_string();
        Ok(Image { media_type: "image/png".into(), data })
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

    /// Clicks into a field as a person would, unless it already has focus, and leaves the
    /// caret at the end of what is there, or all of it selected (`all`). Keys then go to
    /// it: in a frame, only when each iframe on the way is the active element of its
    /// document too. Tells whether it is a field that takes text.
    async fn focus_field(&mut self, f: &Frame, t: &str, all: bool) -> anyhow::Result<bool> {
        let sel = js(t);
        if let Some(what) = self.gx(f, &format!("gx.textless({sel})")).await?.as_str() {
            anyhow::bail!("{t} is a {what}, which takes no text");
        }
        let found = self.locate_in(f, &sel).await?.ok_or_else(|| missing(t))?;
        if !(self.gx(f, &format!("gx.has({sel})")).await? == true && self.frames_active(f).await?) {
            if let Ok(point) = self.click_point_in(f, &sel, &found).await? {
                let size = found.width.min(found.height);
                self.human_click(f, point, size, (found.vw, found.vh), &Press::default()).await?;
                tokio::time::sleep(Duration::from_millis(human_ms(250.0, 0.4, 100.0, 900.0) as u64)).await;
            }
        }
        let caret = if all { "all" } else { "end" };
        let took = self.gx(f, &format!("gx.focus({sel}, '{caret}')")).await?;
        let text = match took.as_str().unwrap_or("") {
            "ok" => true,
            "other" => false,
            "frame" => anyhow::bail!("{t:?} is an iframe; use the ref of the field inside it, or pass it as frame"),
            "missing" => return Err(missing(t)),
            state => anyhow::bail!("the field {t} is {state}"),
        };
        if !self.frames_active(f).await? {
            anyhow::bail!("{t:?} cannot get the keyboard: something covers it; scroll or close what is over it");
        }
        Ok(text)
    }

    /// Whether each iframe on the way to the frame is the active element of its
    /// document, so that keys pressed in the page reach the frame.
    async fn frames_active(&mut self, f: &Frame) -> anyhow::Result<bool> {
        for (i, hop) in f.hops.iter().enumerate() {
            let parent = Frame { hops: f.hops[..i].to_vec() };
            if self.gx(&parent, &format!("gx.active({})", hop.selector)).await? != true {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Where a mouse action goes (see `Session::aim`).
struct Aim {
    name: String,
    size: f64,
    view: (f64, f64),
    center: (f64, f64),
    frame: Frame,
    /// What finds the element, as a JSON string; empty for a point.
    target: String,
    point: Result<(f64, f64), String>,
}

/// The most of a text that fits, from byte `offset` on, saying where to go on.
fn clip_from(s: &str, offset: usize) -> anyhow::Result<String> {
    let edge = |mut i: usize| {
        i = i.min(s.len());
        while !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    if offset > 0 && offset >= s.len() {
        anyhow::bail!("the text ends at byte {}", s.len());
    }
    let start = edge(offset);
    let end = edge(start + MAX_TEXT);
    if end == s.len() {
        return Ok(s[start..].to_string());
    }
    Ok(format!("{}\n… [{} bytes truncated; go on with offset {end}]", &s[start..end], s.len() - end))
}

/// At most `max` characters.
fn clip_to(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect::<String>() + "…"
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
            s.doing.clear();
            let res = Self::act_on_tab(s, action.clone(), retried).await;
            let doing = std::mem::take(&mut s.doing);
            let mut out = match res {
                Ok(out) => out,
                // The browser went away since the last call: start it and look again. One
                // that went away under an action may have done it, so that is not repeated.
                Err(e) if is_disconnect(&e) => {
                    *guard = None;
                    if retried || !doing.is_empty() {
                        return Err(e.context(format!("{doing} The browser went away")));
                    }
                    retried = true;
                    continue;
                }
                // The action opened a dialog, which holds the page until it is answered.
                Err(e) if is_dialog(&e) && !doing.is_empty() => VmOutput::text(format!("{doing}\n{e}")),
                Err(e) if is_tab_gone(&e) => {
                    let note = s.ensure_tab().await?.unwrap_or_default();
                    if doing.is_empty() {
                        anyhow::bail!("{note} Nothing was done; look at the page before going on");
                    }
                    VmOutput::text(format!("{doing}\n{note}\n{}", s.head().await?))
                }
                Err(e) => return Err(e),
            };
            let notices = std::mem::take(&mut s.wire.events.lock().unwrap().notices);
            for n in notices {
                out.text.push_str(&format!("\n{n}"));
            }
            return Ok(out);
        }
    }

    async fn act_on_tab(s: &mut Session, action: BrowserAction, restarted: bool) -> anyhow::Result<VmOutput> {
        use BrowserAction as A;
        if let A::Dialog { accept, text } = action {
            return Self::answer(s, accept, text).await;
        }
        if let Some(d) = s.wire.dialog() {
            return Err(d.into());
        }
        let note = s.ensure_tab().await?;
        let anywhere = matches!(
            action,
            A::Navigate { .. }
                | A::NewTab { .. }
                | A::SwitchTab { .. }
                | A::CloseTab { .. }
                | A::Tabs
                | A::PasskeyRequest { .. }
        );
        // The page the action was meant for is not there: doing it to another one is worse
        // than not doing it.
        if !anywhere {
            if restarted && s.top_url().await? == "about:blank" {
                anyhow::bail!(
                    "the browser was closed since and has been started again; its pages are gone. Navigate first"
                );
            }
            if let Some(n) = note.as_deref().filter(|n| n.starts_with("The tab was closed")) {
                anyhow::bail!("{n} Nothing was done; look at the page before going on");
            }
        }
        let mut out = Self::act(s, action).await?;
        if let Some(n) = note {
            out.text.push_str(&format!("\n{n}"));
        }
        Ok(out)
    }

    /// Answers the open dialog and tells what came of it.
    async fn answer(s: &mut Session, accept: bool, text: Option<String>) -> anyhow::Result<VmOutput> {
        let Some(d) = s.wire.dialog() else { anyhow::bail!("no dialog is open") };
        let msg = if s.kind == Kind::Firefox {
            let mut params = json!({ "context": d.at, "accept": accept });
            if let Some(t) = text.filter(|_| accept && d.kind == "prompt") {
                params["userText"] = json!(t);
            }
            json!({ "method": "browsingContext.handleUserPrompt", "params": params })
        } else {
            let mut params = json!({ "accept": accept });
            if d.kind == "prompt" {
                params["promptText"] = json!(text.unwrap_or_else(|| d.default.clone()));
            }
            json!({ "method": "Page.handleJavaScriptDialog", "params": params, "sessionId": d.at })
        };
        s.wire.call(msg, true).await?;
        s.wire.dialog_closed().await;
        s.doing = format!("{} the {}.", if accept { "Accepted" } else { "Dismissed" }, d.kind);
        s.report(s.doing.clone()).await
    }

    async fn act(s: &mut Session, action: BrowserAction) -> anyhow::Result<VmOutput> {
        match action {
            BrowserAction::Navigate { url } => {
                let url = full_url(&url);
                s.doing = format!("Opening {url}.");
                if s.navigate(&url).await? {
                    s.seen = None;
                }
                s.report(String::new()).await
            }
            BrowserAction::Click { selector, frame } => {
                let at = Spot { selector: Some(selector), ..Default::default() };
                Self::click(s, at, Press::default(), frame).await
            }
            BrowserAction::ClickWith { at, button, count, modifiers, frame } => {
                let press = Press {
                    button: match button.as_deref().unwrap_or("left") {
                        "left" => 0,
                        "middle" => 1,
                        "right" => 2,
                        b => anyhow::bail!("unknown mouse button {b:?}; use left, middle or right"),
                    },
                    count: count.clamp(1, 3),
                    modifiers: keys::modifiers(modifiers.as_deref().unwrap_or("")).map_err(anyhow::Error::msg)?,
                };
                Self::click(s, at, press, frame).await
            }
            BrowserAction::Type { selector, text, frame } => {
                Self::type_text(s, &selector, &text, false, false, frame).await
            }
            BrowserAction::TypeWith { selector, text, clear, submit, frame } => {
                Self::type_text(s, &selector, &text, clear, submit, frame).await
            }
            BrowserAction::Press { key, frame } => {
                keys::chord(&key).map_err(anyhow::Error::msg)?;
                let f = match frame {
                    Some(_) => s.frame(frame.as_deref()).await?,
                    None => s.focused_frame().await?,
                };
                s.doing = format!("Pressed {key}.");
                s.press(&f, &key).await?;
                s.report(s.doing.clone()).await
            }
            BrowserAction::Select { selector, values, frame } => {
                let (f, t) = s.place(&selector, frame.as_deref()).await?;
                let r = s.gx(&f, &format!("gx.select({}, {})", js(&t), json!(values))).await?;
                match r["error"].as_str() {
                    Some("missing") => return Err(missing(&t)),
                    Some(why) => anyhow::bail!("{why}"),
                    None => {}
                }
                let picked: Vec<&str> =
                    r["picked"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                s.doing = format!("Chose {} in {t}.", picked.join(", "));
                s.report(s.doing.clone()).await
            }
            BrowserAction::Hover { at, frame } => {
                let aim = s.aim(&at, frame.as_deref()).await?;
                let point = aim.point.as_ref().map_err(|c| cannot_reach(&aim.name, c))?;
                s.doing = format!("The mouse is over {}.", aim.name);
                let mut steps = s.path_to(*point, aim.size, aim.view);
                steps.push(Mouse::Pause(human_ms(250.0, 0.3, 120.0, 600.0) as u64));
                s.mouse_steps(&aim.frame, steps, &[]).await?;
                s.report(s.doing.clone()).await
            }
            BrowserAction::Drag { from, to, frame } => Self::drag(s, from, to, frame).await,
            BrowserAction::Scroll { selector, direction, amount, frame } => {
                Self::scroll(s, selector, direction, amount, frame).await
            }
            BrowserAction::Wait { text, gone, selector, url, ms, frame } => {
                Self::wait(s, text, gone, selector, url, ms, frame).await
            }
            BrowserAction::Dialog { .. } => anyhow::bail!("no dialog is open"),
            BrowserAction::Snapshot { selector, query, interactive, offset, frame } => {
                Self::snapshot(s, selector, query, interactive, offset, frame).await
            }
            BrowserAction::Screenshot => {
                let image = s.screenshot(None).await?;
                let (w, h) = s.viewport().await?;
                Ok(VmOutput {
                    text: format!("{}\nviewport: {w}x{h}", s.head().await?),
                    images: vec![image],
                    ..Default::default()
                })
            }
            BrowserAction::ScreenshotWith { selector, labels, frame } => {
                Self::picture(s, selector, labels, frame).await
            }
            BrowserAction::GetText { selector, frame } => Self::text(s, selector, 0, frame).await,
            BrowserAction::TextFrom { selector, offset, frame } => Self::text(s, selector, offset, frame).await,
            BrowserAction::Eval { script, frame } => {
                let f = s.frame(frame.as_deref()).await?;
                let v = s.eval_in(&f, &script).await?;
                Ok(VmOutput::text(clip_from(&serde_json::to_string_pretty(&v)?, 0)?))
            }
            BrowserAction::Back => {
                s.history(-1).await?;
                s.doing = "Went back.".into();
                s.report(s.doing.clone()).await
            }
            BrowserAction::Forward => {
                s.history(1).await?;
                s.doing = "Went forward.".into();
                s.report(s.doing.clone()).await
            }
            BrowserAction::Reload => {
                s.reload().await?;
                s.doing = "Loaded the page again.".into();
                s.report(s.doing.clone()).await
            }
            BrowserAction::Tabs => Ok(VmOutput::text(s.tab_list().await?)),
            BrowserAction::NewTab { url } => {
                s.new_tab().await?;
                s.doing = format!("Opened tab {}.", s.tab_name(&s.context));
                if let Some(url) = url.filter(|u| !u.trim().is_empty()) {
                    s.navigate(&full_url(&url)).await?;
                    return s.report(s.doing.clone()).await;
                }
                Ok(VmOutput::text(s.doing.clone()))
            }
            BrowserAction::SwitchTab { tab } => {
                let context = s.tab(&tab)?;
                s.use_tab(context).await?;
                s.doing = format!("Now in tab {}.", s.tab_name(&s.context));
                s.report(s.doing.clone()).await
            }
            BrowserAction::CloseTab { tab } => {
                let context = match &tab {
                    Some(t) => s.tab(t)?,
                    None => s.context.clone(),
                };
                let name = s.tab_name(&context);
                // First to the tab that stays: the browser would quit with its last tab, and
                // Firefox can show no other once the one on show is gone.
                if context == s.context {
                    match s.tabs.iter().rfind(|t| t.context != context).map(|t| t.context.clone()) {
                        Some(next) => s.use_tab(next).await?,
                        None => s.new_tab().await?,
                    }
                }
                if s.kind == Kind::Firefox {
                    s.call_in(&context, "browsingContext.close", json!({ "context": context })).await?;
                } else {
                    s.call("Target.closeTarget", json!({ "targetId": context })).await?;
                    // It answers before the tab is gone.
                    for _ in 0..20 {
                        if !s.contexts().await?.iter().any(|(c, _)| *c == context) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
                s.ensure_tab().await?;
                Ok(VmOutput::text(format!("Closed tab {name}.\n{}", s.tab_list().await?)))
            }
            BrowserAction::Upload { selector, paths, frame } => {
                for p in &paths {
                    match tokio::fs::metadata(p).await {
                        Ok(m) if m.is_file() => {}
                        Ok(_) => anyhow::bail!("{p} is not a file"),
                        Err(e) => anyhow::bail!("cannot read {p}: {e}"),
                    }
                }
                let (f, t) = s.place(&selector, frame.as_deref()).await?;
                let sel = js(&t);
                if s.gx(&f, &format!("gx.say({sel})")).await?.is_null() {
                    return Err(missing(&t));
                }
                let el = s.gx_raw(&f, &format!("gx.fileField({sel})")).await?;
                let none = || {
                    anyhow::anyhow!("{t} is not a file field and has none near it; take a snapshot and use the ref of a \"file input\"")
                };
                if s.kind == Kind::Firefox {
                    let id = el["sharedId"].as_str().ok_or_else(none)?;
                    let ctx = s.ctx_of(&f);
                    let params = json!({ "context": ctx, "element": { "sharedId": id }, "files": paths });
                    s.call_in(&ctx, "input.setFiles", params).await?;
                } else {
                    let id = el["objectId"].as_str().ok_or_else(none)?;
                    s.call("DOM.setFileInputFiles", json!({ "files": paths, "objectId": id })).await?;
                }
                s.doing = format!("Put {} into {t}.", paths.join(", "));
                s.report(s.doing.clone()).await
            }
            BrowserAction::Console { query } => {
                if s.kind == Kind::Chromium {
                    // A page can tell that something listens to its console, so that is on
                    // for this moment only; what was logged before comes with it.
                    s.wire.events.lock().unwrap().console.clear();
                    s.call("Runtime.enable", json!({})).await?;
                    s.call("Log.enable", json!({})).await?;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    s.call("Runtime.disable", json!({})).await?;
                    s.call("Log.disable", json!({})).await?;
                }
                let lines: Vec<String> = s.wire.events.lock().unwrap().console.iter().cloned().collect();
                Ok(VmOutput::text(log("console message", &lines, query.as_deref())))
            }
            BrowserAction::Network { query } => {
                let lines: Vec<String> = s.wire.events.lock().unwrap().requests.iter().cloned().collect();
                Ok(VmOutput::text(log("request", &lines, query.as_deref())))
            }
            BrowserAction::Fill { selector, text, sites, frame } => {
                let (f, t) = s.place(&selector, frame.as_deref()).await?;
                let urls = s.chain_urls(&f).await?;
                check_chain(&urls, &sites)?;
                s.focus_field(&f, &t, false).await?;
                // Snapshots show the field only as filled from now on.
                let keep = format!("gx.fromVault({})", js(&t));
                s.gx(&f, &keep).await?;
                s.insert_text(&f, &text).await?;
                let _ = s.gx(&f, &keep).await;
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
                s.quiet().await?;
                Ok(VmOutput::text(s.summary().await?))
            }
        }
    }

    async fn click(s: &mut Session, at: Spot, press: Press, frame: Option<String>) -> anyhow::Result<VmOutput> {
        let aim = s.aim(&at, frame.as_deref()).await?;
        let button = ["", "Middle-", "Right-"][usize::from(press.button.min(2))];
        let times = ["", "", "Double-", "Triple-"][press.count.min(3) as usize];
        let mut verb = format!("{button}{times}clicked").to_lowercase();
        verb[..1].make_ascii_uppercase();
        match &aim.point {
            Ok(point) => {
                s.doing = format!("{verb} {}.", aim.name);
                s.human_click(&aim.frame, *point, aim.size, aim.view, &press).await?;
            }
            Err(cover) if press.button != 0 || press.count != 1 || !press.modifiers.is_empty() => {
                return Err(cannot_reach(&aim.name, cover));
            }
            // Hidden or covered: a mouse cannot reach it, so click it from script.
            Err(cover) => {
                let why =
                    if cover.is_empty() { "it takes no room on screen".into() } else { format!("{cover} covers it") };
                s.doing = format!("Clicked {} from script, since the mouse cannot reach it: {why}.", aim.name);
                s.gx(&aim.frame, &format!("gx.click({})", aim.target)).await?;
            }
        }
        s.report(s.doing.clone()).await
    }

    async fn type_text(
        s: &mut Session,
        selector: &str,
        text: &str,
        clear: bool,
        submit: bool,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        if selector.trim().is_empty() {
            return Self::type_at_focus(s, text, clear, submit, frame).await;
        }
        let (f, t) = s.place(selector, frame.as_deref()).await?;
        let sel = js(&t);
        let name = s.gx(&f, &format!("gx.say({sel})")).await?;
        let name = name.as_str().ok_or_else(|| missing(&t))?.to_string();
        // A date, a colour or a slider takes no typing.
        let set = s.gx(&f, &format!("gx.set({sel}, {})", js(text))).await?;
        match set.as_str() {
            Some("ok") => s.doing = format!("Set {t} ({name}) to {text}."),
            Some(why) => anyhow::bail!("{why}"),
            None => {
                let field = s.focus_field(&f, &t, clear).await?;
                let what = if text.is_empty() && clear {
                    format!("Emptied {t} ({name})")
                } else {
                    format!("Typed {} characters into {t} ({name})", text.chars().count())
                };
                let note = if field { "." } else { ", which is not a text field: the keys went to it anyway." };
                s.doing = format!("{what}{note}");
                if text.is_empty() && clear {
                    s.press(&f, "Delete").await?;
                } else {
                    s.insert_text(&f, text).await?;
                }
            }
        }
        if submit {
            s.doing = format!("{} Then pressed Enter.", s.doing);
            s.press(&f, "Enter").await?;
        }
        s.report(s.doing.clone()).await
    }

    /// Types where the caret is: for editors whose text is drawn on a canvas or that move
    /// the focus on by themselves.
    async fn type_at_focus(
        s: &mut Session,
        text: &str,
        clear: bool,
        submit: bool,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        let f = match frame {
            Some(_) => s.frame(frame.as_deref()).await?,
            None => s.focused_frame().await?,
        };
        s.doing = format!("Typed {} characters where the focus is.", text.chars().count());
        if clear {
            s.press(&f, "Control+a").await?;
            s.press(&f, "Delete").await?;
        }
        if !text.is_empty() {
            s.insert_text(&f, text).await?;
        }
        if submit {
            s.doing = format!("{} Then pressed Enter.", s.doing);
            s.press(&f, "Enter").await?;
        }
        s.report(s.doing.clone()).await
    }

    async fn drag(s: &mut Session, from: Spot, to: Spot, frame: Option<String>) -> anyhow::Result<VmOutput> {
        // Both ends must be on screen at once; the start is the one that has to be reached.
        s.aim(&to, frame.as_deref()).await?;
        let a = s.aim(&from, frame.as_deref()).await?;
        let start = *a.point.as_ref().map_err(|c| cannot_reach(&a.name, c))?;
        let b = s.aim_still(&to, frame.as_deref()).await?;
        if a.frame != b.frame {
            anyhow::bail!("cannot drag from one frame to another");
        }
        // What is over the end (another card, the handle of a slider) is no obstacle to a drop.
        let end = b.point.clone().unwrap_or(b.center);
        if !(0.0..b.view.0).contains(&end.0) || !(0.0..b.view.1).contains(&end.1) {
            anyhow::bail!("{} and {} are not on screen at the same time; drag in shorter steps", a.name, b.name);
        }
        s.doing = format!("Dragged {} to {}.", a.name, b.name);
        let mut steps = s.path_to(start, a.size, a.view);
        steps.push(Mouse::Pause(human_ms(110.0, 0.45, 30.0, 500.0) as u64));
        steps.push(Mouse::Down(0));
        steps.push(Mouse::Pause(human_ms(180.0, 0.3, 100.0, 400.0) as u64));
        s.mouse_steps(&a.frame, steps, &[]).await?;
        let (ox, oy) = s.frame_offset(&a.frame).await?;
        let points = json!([start.0 - ox, start.1 - oy, end.0 - ox, end.1 - oy]);
        let native = s.gx(&a.frame, &format!("gx.dnd(...{points})")).await?;
        if !native.is_null() {
            s.mouse_steps(&a.frame, vec![Mouse::Up(0)], &[]).await?;
            s.gx(&a.frame, "gx.dndEnd()").await?;
            if native == false {
                s.doing = format!("Dragged {} to {}, which does not take it.", a.name, b.name);
            }
            return s.report(s.doing.clone()).await;
        }
        let mut steps: Vec<Mouse> =
            mouse_path(start, end, b.size, a.view).into_iter().map(|(x, y, ms)| Mouse::Move(x, y, ms)).collect();
        // Drop targets notice a pointer that moves over them, not one that arrives.
        steps.push(Mouse::Move(end.0 + 1.0, end.1, 30));
        steps.push(Mouse::Move(end.0, end.1, 30));
        steps.push(Mouse::Pause(human_ms(180.0, 0.3, 100.0, 400.0) as u64));
        steps.push(Mouse::Up(0));
        s.mouse_steps(&a.frame, steps, &[]).await?;
        s.report(s.doing.clone()).await
    }

    async fn scroll(
        s: &mut Session,
        selector: Option<String>,
        direction: Option<String>,
        amount: Option<f64>,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        let (f, t) = match &selector {
            Some(sel) => s.place(sel, frame.as_deref()).await.map(|(f, t)| (f, Some(t)))?,
            None => (s.frame(frame.as_deref()).await?, None),
        };
        let Some(dir) = direction.map(|d| d.trim().to_ascii_lowercase()).filter(|d| !d.is_empty()) else {
            let Some(t) = t else {
                anyhow::bail!(
                    "give direction (up, down, left, right, top, bottom), or selector to scroll to an element"
                )
            };
            s.locate_in(&f, &js(&t)).await?.ok_or_else(|| missing(&t))?;
            s.doing = format!("Scrolled to {t}.");
            return s.report_screen(s.doing.clone()).await;
        };
        let (dx, dy, end) = match dir.as_str() {
            "down" => (0.0, 1.0, false),
            "up" => (0.0, -1.0, false),
            "right" => (1.0, 0.0, false),
            "left" => (-1.0, 0.0, false),
            "bottom" => (0.0, 1.0, true),
            "top" => (0.0, -1.0, true),
            d => anyhow::bail!("unknown direction {d:?}; use up, down, left, right, top or bottom"),
        };
        let sel = match &t {
            Some(t) => {
                s.locate_in(&f, &js(t)).await?.ok_or_else(|| missing(t))?;
                js(t)
            }
            None => "null".into(),
        };
        let (ox, oy) = s.frame_offset(&f).await?;
        let (mx, my) = (s.mouse.0 - ox, s.mouse.1 - oy);
        let to = s.gx(&f, &format!("gx.wheel({sel}, {dx}, {dy}, {mx}, {my})")).await?;
        let n = |v: &Value, k: &str| v[k].as_f64().unwrap_or(0.0);
        if to["end"] == true {
            let what = if n(&to, "max") > 0.0 { "is already at that end" } else { "does not scroll that way" };
            return Ok(VmOutput::text(format!("It {what}.\n{}", s.head().await?)));
        }
        s.doing = format!("Scrolled {}{dir}.", if end { "to the " } else { "" });
        let far = if end { n(&to, "max") + 1.0 } else { n(&to, "size") * 0.9 * amount.unwrap_or(1.0).clamp(0.1, 20.0) };
        let mut moved = false;
        if let (false, Some(x), Some(y)) = (end, to["x"].as_f64(), to["y"].as_f64()) {
            let view = s.viewport().await?;
            let point = (x + ox, y + oy);
            if (point.0 - s.mouse.0).hypot(point.1 - s.mouse.1) > 1.0 {
                let steps = s.path_to(point, 100.0, view);
                s.mouse_steps(&f, steps, &[]).await?;
            }
            // A long way goes in bigger turns, not in more of them.
            let notch = WHEEL_NOTCH.max(far / 25.0);
            let notches = (far / notch).round().max(1.0) as usize;
            s.wheel(&f, notches, (dx * notch, dy * notch), view).await?;
            moved = s.scrolled(&f, dy != 0.0).await? != n(&to, "at");
        }
        // To an end, or where the wheel does nothing.
        if !moved {
            s.gx(&f, &format!("gx.scrollBy({}, {})", dx * far, dy * far)).await?;
            s.scrolled(&f, dy != 0.0).await?;
        }
        let now = s.gx(&f, &format!("gx.scrolled({})", dy != 0.0)).await?;
        let what = format!("{} It is at {} of {} px.", s.doing, n(&now, "at"), n(&now, "max"));
        s.report_screen(what).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn wait(
        s: &mut Session,
        text: Option<String>,
        gone: Option<String>,
        selector: Option<String>,
        url: Option<String>,
        ms: Option<u64>,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        let given = |v: Option<String>| v.filter(|t| !t.trim().is_empty());
        let (text, gone, selector, url) = (given(text), given(gone), given(selector), given(url));
        if text.is_none() && gone.is_none() && selector.is_none() && url.is_none() {
            let ms = ms.unwrap_or(1000).min(MAX_WAIT);
            tokio::time::sleep(Duration::from_millis(ms)).await;
            return s.report(format!("Waited {ms} ms.")).await;
        }
        let ms = ms.unwrap_or(10_000).min(MAX_WAIT);
        let start = tokio::time::Instant::now();
        let quoted = |v: &Option<String>| v.as_deref().map_or("null".into(), js);
        // An element is looked for where it is said to be; text wherever the page shows it.
        let (home, sel) = match &selector {
            Some(sel) if ref_number(target(sel)).is_some() => {
                s.place(sel, None).await.map(|(f, t)| (Some(f), Some(t)))?
            }
            sel => (None, sel.clone()),
        };
        loop {
            let fatal = |e: &anyhow::Error| is_disconnect(e) || is_tab_gone(e) || is_dialog(e);
            let mut places = match (&home, &frame) {
                (Some(f), _) => vec![f.clone()],
                (None, Some(_)) => match s.frame(frame.as_deref()).await {
                    Ok(f) => vec![f],
                    Err(e) if fatal(&e) => return Err(e),
                    Err(_) => Vec::new(),
                },
                (None, None) => vec![Frame::default()],
            };
            if home.is_none() && frame.is_none() {
                places.extend(s.frames.iter().cloned());
            }
            let call = format!("gx.check({}, {}, {})", quoted(&text), quoted(&gone), quoted(&sel));
            let (mut has_text, mut is_gone, mut has_el) = (text.is_none(), true, sel.is_none());
            for (i, f) in places.iter().enumerate() {
                match s.gx(f, &call).await {
                    Ok(r) => {
                        has_text |= r[0] == true;
                        is_gone &= r[1] == true;
                        has_el |= r[2] == true;
                    }
                    Err(e) if fatal(&e) || e.to_string().contains("CSS selector") => return Err(e),
                    // Between two pages there is nothing to ask; a frame that went away has nothing.
                    Err(_) if i == 0 => is_gone = gone.is_none(),
                    Err(_) => {}
                }
            }
            let mut left = Vec::new();
            if let Some(t) = text.as_ref().filter(|_| !has_text) {
                left.push(format!("the text {t:?} is not on the page"));
            }
            if let Some(t) = gone.as_ref().filter(|_| !is_gone) {
                left.push(format!("the text {t:?} is still on the page"));
            }
            if let Some(t) = sel.as_ref().filter(|_| !has_el) {
                left.push(format!("nothing visible matches {t:?}"));
            }
            if let Some(u) = &url {
                let now = s.top_url().await?;
                if !url_matches(&now, u) {
                    left.push(format!("the address is {now}"));
                }
            }
            let waited = start.elapsed();
            if left.is_empty() {
                return s.report(format!("It is there after {:.1} s.", waited.as_secs_f64())).await;
            }
            if waited >= Duration::from_millis(ms) {
                anyhow::bail!("after {:.1} s {}", waited.as_secs_f64(), left.join(" and "));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn snapshot(
        s: &mut Session,
        selector: Option<String>,
        query: Option<String>,
        interactive: bool,
        offset: usize,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        s.wait_ready(tokio::time::Instant::now() + LOAD).await?;
        let (f, t) = match &selector {
            Some(sel) => s.place(sel, frame.as_deref()).await.map(|(f, t)| (f, Some(t)))?,
            None => (s.frame(frame.as_deref()).await?, None),
        };
        let look = s.look(&f, t.as_deref()).await?;
        let words: Vec<String> = query.iter().flat_map(|q| q.split_whitespace()).map(str::to_lowercase).collect();
        let lines: Vec<&Line> = look
            .lines
            .iter()
            .filter(|l| !interactive || l.control)
            .filter(|l| {
                let text = l.text.to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect();
        let mut out = s.head().await?;
        if lines.is_empty() {
            out.push_str(&match look.lines.len() {
                0 => "\nThe page shows no text or controls; take a screenshot to see it.".to_string(),
                n => format!("\nNone of the {n} lines match."),
            });
            return Ok(VmOutput::text(out));
        }
        if offset >= lines.len() {
            anyhow::bail!("offset {offset} is past the end: there are {} lines", lines.len());
        }
        let (text, n) = fit(lines[offset..].iter().map(|l| l.text.as_str()), MAX_SNAPSHOT);
        let end = offset + n;
        out.push_str(&match (offset, end == lines.len()) {
            (0, true) => format!("\nsnapshot:{text}"),
            _ => format!("\nsnapshot, lines {offset} to {} of {}:{text}", end - 1, lines.len()),
        });
        if end < lines.len() {
            out.push_str(&format!("\n… go on with offset {end}, or narrow it with query, interactive or selector"));
        }
        Ok(VmOutput::text(out))
    }

    /// A screenshot of an element, or with refs drawn on the controls.
    async fn picture(
        s: &mut Session,
        selector: Option<String>,
        labels: bool,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        let mut text = String::new();
        let clip = match &selector {
            Some(sel) => {
                let (f, t) = s.place(sel, frame.as_deref()).await?;
                let b = s.locate_in(&f, &js(&t)).await?.ok_or_else(|| missing(&t))?;
                let (l, u) = (b.left.max(0.0).floor(), b.top.max(0.0).floor());
                let (r, d) = ((b.left + b.width).min(b.vw).ceil(), (b.top + b.height).min(b.vh).ceil());
                if r - l < 1.0 || d - u < 1.0 {
                    anyhow::bail!("{t} takes no room on screen");
                }
                text = format!("\n{t}, at ({l}, {u}) in the viewport, {}x{}", r - l, d - u);
                Some([l, u, r - l, d - u])
            }
            None => None,
        };
        let mut drawn = Vec::new();
        if labels {
            // A look gives every control its ref. The agent does not see this one, so what
            // it saw last stays what changes are told against.
            let seen = s.seen.take();
            s.look(&Frame::default(), None).await?;
            s.seen = seen;
            drawn.push(Frame::default());
            drawn.extend(s.frames.iter().cloned());
            for f in &drawn {
                let _ = s.gx(f, "gx.labels(true)").await;
            }
        }
        let image = s.screenshot(clip).await;
        for f in &drawn {
            let _ = s.gx(f, "gx.labels(false)").await;
        }
        let image = image?;
        if clip.is_none() {
            let (w, h) = s.viewport().await?;
            text.push_str(&format!("\nviewport: {w}x{h}"));
        }
        if labels {
            text.push_str("\nThe labels are refs: pass one as selector.");
        }
        Ok(VmOutput { text: format!("{}{text}", s.head().await?), images: vec![image], ..Default::default() })
    }

    async fn text(
        s: &mut Session,
        selector: Option<String>,
        offset: usize,
        frame: Option<String>,
    ) -> anyhow::Result<VmOutput> {
        let (f, t) = match &selector {
            Some(sel) => s.place(sel, frame.as_deref()).await.map(|(f, t)| (f, Some(t)))?,
            None => (s.frame(frame.as_deref()).await?, None),
        };
        let v = s.gx(&f, &format!("gx.text({})", t.as_deref().map_or("null".into(), js))).await?;
        let text = v.as_str().ok_or_else(|| missing(t.as_deref().unwrap_or("body")))?;
        Ok(VmOutput::text(clip_from(text, offset)?))
    }
}

/// The mouse cannot get to an element.
fn cannot_reach(name: &str, cover: &str) -> anyhow::Error {
    if cover.is_empty() {
        anyhow::anyhow!("the mouse cannot reach {name}: it takes no room on screen")
    } else {
        anyhow::anyhow!("the mouse cannot reach {name}: {cover} covers it")
    }
}

/// The newest lines of a log that have all the words of `query`, as many as fit.
fn log(what: &str, lines: &[String], query: Option<&str>) -> String {
    let words: Vec<String> = query.unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
    let found: Vec<&String> = lines
        .iter()
        .filter(|l| {
            let l = l.to_lowercase();
            words.iter().all(|w| l.contains(w))
        })
        .collect();
    if found.is_empty() {
        return if words.is_empty() {
            format!("No {what}s since the page was opened.")
        } else {
            format!("No {what} matches.")
        };
    }
    let (_, n) = fit(found.iter().rev().map(|l| l.as_str()), MAX_LOG);
    let (text, _) = fit(found[found.len() - n..].iter().map(|l| l.as_str()), usize::MAX);
    let part = if n < found.len() { format!("the last {n} of {}", found.len()) } else { found.len().to_string() };
    format!("{what}s ({part}):{text}")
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
        let t = |top: f64, height: f64| Target {
            left: 100.0,
            top,
            width: 100.0,
            height,
            vw: 1280.0,
            vh: 800.0,
            up: true,
            down: true,
        };
        assert_eq!(scroll_needed(&t(300.0, 40.0)), 0.0);
        assert!(scroll_needed(&t(1500.0, 40.0)) > 0.0);
        assert!(scroll_needed(&t(-400.0, 40.0)) < 0.0);
        assert!(scroll_needed(&t(10.0, 40.0)) < 0.0);
        assert_eq!(scroll_needed(&t(-500.0, 3000.0)), 0.0);
        assert!(scroll_needed(&t(700.0, 3000.0)) > 0.0);
    }
}
