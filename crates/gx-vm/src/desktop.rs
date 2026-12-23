//! Desktop (GUI) control on the VM's X display via `xdotool` and ImageMagick `import`.
//!
//! The model gets screenshots no larger than what it sees sharply (`MAX_EDGE`); a larger
//! screen is scaled down, and the points it gives are scaled back up. After an action the
//! screenshot waits until the screen stands still, and tells when nothing changed.
use base64::Engine;
use gx_proto::vm::{DesktopAction, Image, VmOutput};
use std::{
    hash::{Hash, Hasher},
    sync::Mutex,
    time::Duration,
};

/// The longest side of a screenshot, in pixels. Models scale larger images down themselves,
/// and then their points are off.
const MAX_EDGE: f64 = 1568.0;
/// Longest a command of ours may take, besides the time it is told to wait.
const PATIENCE: Duration = Duration::from_secs(30);
/// Longest a key is held, in milliseconds.
const MAX_HOLD: u64 = 30_000;
const ELEMENTS_PY: &str = include_str!("desktop/elements.py");
/// Bytes of a list of controls.
const MAX_ELEMENTS: usize = 12_000;

/// The last screen the model saw, as a hash.
static SEEN: Mutex<Option<u64>> = Mutex::new(None);

struct Ran {
    out: Vec<u8>,
    err: String,
    code: Option<i32>,
}

async fn exec(args: &[&str], stdin: Option<&str>, longer: Duration) -> anyhow::Result<Ran> {
    let mut cmd = tokio::process::Command::new(args[0]);
    cmd.args(&args[1..])
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // xdotool reads what it types by the locale, and stops at Korean in the C one.
        .env("LC_ALL", "C.UTF-8")
        .kill_on_drop(true);
    if args[0].ends_with("python3") {
        if let Some(bus) = accessibility_bus().await {
            cmd.env("AT_SPI_BUS_ADDRESS", bus);
        }
    }
    let run = async {
        let mut child = cmd
            .spawn()
            .map_err(|e| anyhow::anyhow!("{} unavailable: {e} (is this computer's image desktop-enabled?)", args[0]))?;
        if let Some(text) = stdin {
            use tokio::io::AsyncWriteExt;
            let mut pipe = child.stdin.take().expect("stdin");
            pipe.write_all(text.as_bytes()).await?;
        }
        anyhow::Ok(child.wait_with_output().await?)
    };
    let out = tokio::time::timeout(PATIENCE + longer, run)
        .await
        .map_err(|_| anyhow::anyhow!("{} did not finish in time", args[0]))??;
    Ok(Ran {
        out: out.stdout,
        err: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        code: if out.status.success() { Some(0) } else { out.status.code() },
    })
}

async fn sh(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let r = exec(args, None, Duration::ZERO).await?;
    if r.code != Some(0) {
        anyhow::bail!("{} failed: {}", args[0], r.err);
    }
    Ok(r.out)
}

async fn text(args: &[&str]) -> String {
    sh(args).await.map(|o| String::from_utf8_lossy(&o).trim().to_string()).unwrap_or_default()
}

fn need_display() -> anyhow::Result<()> {
    if std::env::var_os("DISPLAY").is_none() {
        anyhow::bail!("no X display (DISPLAY unset); this computer has no desktop");
    }
    Ok(())
}

/// The screen's size, and that of the screenshots the model gets of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Screen {
    w: i32,
    h: i32,
    /// Screenshot pixels per screen pixel, at most 1.
    scale: f64,
}

impl Screen {
    fn new(w: i32, h: i32) -> Self {
        Self { w, h, scale: (MAX_EDGE / f64::from(w.max(h).max(1))).min(1.0) }
    }

    async fn get() -> anyhow::Result<Self> {
        need_display()?;
        let out = sh(&["xdotool", "getdisplaygeometry"]).await?;
        let out = String::from_utf8_lossy(&out);
        let mut n = out.split_whitespace().map(str::parse::<i32>);
        match (n.next(), n.next()) {
            (Some(Ok(w)), Some(Ok(h))) => Ok(Self::new(w, h)),
            _ => anyhow::bail!("cannot tell the screen's size from {out:?}"),
        }
    }

    /// The size of a screenshot.
    fn shot(&self) -> (i32, i32) {
        let n = |v: i32| (f64::from(v) * self.scale).round() as i32;
        (n(self.w), n(self.h))
    }

    /// A point of a screenshot as one of the screen.
    fn point(&self, x: i32, y: i32) -> anyhow::Result<(i32, i32)> {
        let (w, h) = self.shot();
        if x < 0 || y < 0 || x >= w || y >= h {
            anyhow::bail!("({x}, {y}) is outside the screen, whose screenshots are {w}x{h}");
        }
        let n = |v: i32, max: i32| ((f64::from(v) + 0.5) / self.scale).floor().min(f64::from(max - 1)) as i32;
        Ok((n(x, self.w), n(y, self.h)))
    }

    fn to_shot(self, x: i32, y: i32) -> (i32, i32) {
        let n = |v: i32| (f64::from(v) * self.scale).floor() as i32;
        (n(x), n(y))
    }
}

async fn capture(screen: Screen) -> anyhow::Result<Vec<u8>> {
    let size = format!("{}x{}!", screen.shot().0, screen.shot().1);
    let mut args = vec!["import", "-silent", "-window", "root"];
    if screen.scale < 1.0 {
        args.extend(["-resize", &size]);
    }
    // Without the time of day in it, the same screen gives the same bytes.
    args.extend(["-strip", "-define", "png:exclude-chunks=date,time", "png:-"]);
    sh(&args).await
}

fn hash(png: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    png.hash(&mut h);
    h.finish()
}

fn image(png: &[u8]) -> Image {
    Image { media_type: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(png) }
}

/// The screen once it stands still, or after two seconds if it does not, and whether it
/// differs from the one the model saw last.
async fn look(screen: Screen) -> anyhow::Result<(Image, bool)> {
    let end = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut png = capture(screen).await?;
    while tokio::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let now = capture(screen).await?;
        let same = now == png;
        png = now;
        if same {
            break;
        }
    }
    let now = hash(&png);
    let before = SEEN.lock().unwrap().replace(now);
    Ok((image(&png), before != Some(now)))
}

/// Where the pointer is and which window has the focus, for the text of a result.
async fn state(screen: Screen) -> String {
    let (w, h) = screen.shot();
    let mut out = format!("screen: {w}x{h}");
    if let Some((x, y)) = pointer().await {
        let (x, y) = screen.to_shot(x, y);
        out.push_str(&format!(", pointer at ({x}, {y})"));
    }
    if let Some(w) = active_window().await {
        let w = window(&w, screen).await;
        out.push_str(&format!("\nactive window: {} {:?}", w.app, w.title));
    }
    out
}

async fn pointer() -> Option<(i32, i32)> {
    let at = text(&["xdotool", "getmouselocation", "--shell"]).await;
    let get = |k: &str| at.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse::<i32>().ok());
    Some((get("X=")?, get("Y=")?))
}

/// Moves the pointer to (x, y) and waits until it is there. `mousemove --sync` waits for
/// the pointer to move, so for a pointer already there it would hang (about 15 s).
async fn move_to((x, y): (i32, i32)) -> anyhow::Result<()> {
    if pointer().await == Some((x, y)) {
        return Ok(());
    }
    sh(&["xdotool", "mousemove", "--sync", &x.to_string(), &y.to_string()]).await.map(drop)
}

fn button_code(b: Option<&str>) -> anyhow::Result<&'static str> {
    Ok(match b.unwrap_or("left") {
        "left" => "1",
        "middle" => "2",
        "right" => "3",
        b => anyhow::bail!("unknown mouse button {b:?}; use left, middle or right"),
    })
}

// --- Keys

/// A key as xdotool names it (an X keysym), from what models and people call it.
fn keysym(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let known = match lower.as_str() {
        "enter" | "return" => "Return",
        "esc" | "escape" => "Escape",
        "tab" => "Tab",
        "space" | "spacebar" => "space",
        "backspace" => "BackSpace",
        "del" | "delete" => "Delete",
        "ins" | "insert" => "Insert",
        "up" | "arrowup" | "arrow_up" => "Up",
        "down" | "arrowdown" | "arrow_down" => "Down",
        "left" | "arrowleft" | "arrow_left" => "Left",
        "right" | "arrowright" | "arrow_right" => "Right",
        "home" => "Home",
        "end" => "End",
        "pageup" | "page_up" | "pgup" | "prior" => "Page_Up",
        "pagedown" | "page_down" | "pgdn" | "next" => "Page_Down",
        "capslock" | "caps_lock" => "Caps_Lock",
        "printscreen" | "print" => "Print",
        "ctrl" | "control" => "ctrl",
        "shift" => "shift",
        "alt" | "option" => "alt",
        "meta" | "cmd" | "command" | "super" | "win" | "windows" => "super",
        "-" => "minus",
        "+" => "plus",
        "=" => "equal",
        "." => "period",
        "," => "comma",
        "/" => "slash",
        "\\" => "backslash",
        ";" => "semicolon",
        "'" => "apostrophe",
        "`" => "grave",
        "[" => "bracketleft",
        "]" => "bracketright",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    // F1 to F12.
    if lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n)) {
        return lower.to_ascii_uppercase();
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        // Any other character, by its code point.
        (Some(c), None) if !c.is_ascii_alphanumeric() => format!("U{:04X}", c as u32),
        _ => name.into(),
    }
}

/// A combination such as `ctrl+shift+t` for xdotool.
fn combo(s: &str) -> String {
    let (rest, plus) = match s.strip_suffix('+') {
        Some(r) => (r.strip_suffix('+').unwrap_or(r), true),
        None => (s, false),
    };
    let mut keys: Vec<String> = rest.split('+').filter(|p| !p.is_empty()).map(keysym).collect();
    if plus {
        keys.push("plus".into());
    }
    keys.join("+")
}

/// The combinations in a `keys` argument, which are pressed one after another.
fn combos(s: &str) -> Vec<String> {
    let mut out = s.to_string();
    for (spaced, one) in
        [("Page Up", "Page_Up"), ("page up", "Page_Up"), ("Page Down", "Page_Down"), ("page down", "Page_Down")]
    {
        out = out.replace(spaced, one);
    }
    out.split_whitespace().map(combo).collect()
}

/// xdotool with key names: it only warns about the ones it does not know.
async fn keys(args: &[&str], longer: Duration) -> anyhow::Result<()> {
    let r = exec(args, None, longer).await?;
    if let Some(i) = r.err.find("No such key name") {
        let bad = r.err[i..].split('\'').nth(1).unwrap_or("");
        anyhow::bail!("unknown key {bad:?}; use names like Return, Escape, Tab, Up, Page_Down, F5, a character, or a combination like ctrl+shift+t");
    }
    if r.code != Some(0) {
        anyhow::bail!("xdotool failed: {}", r.err);
    }
    Ok(())
}

/// Types into the window that has the focus, from stdin so the text shows on no command
/// line.
async fn type_text(text: &str, delay: &str) -> anyhow::Result<()> {
    let longer = Duration::from_millis(text.chars().count() as u64 * 100);
    // xdotool makes a newline the Linefeed key, which many apps ignore; this is Return.
    let text = &text.replace("\r\n", "\n").replace('\n', "\r");
    let r = exec(&["xdotool", "type", "--clearmodifiers", "--delay", delay, "--file", "-"], Some(text), longer).await?;
    if r.code != Some(0) {
        anyhow::bail!("xdotool failed: {}", r.err);
    }
    Ok(())
}

// --- Windows

/// Window classes of web browsers. A page in one gets secrets only through the browser
/// tool's fill, which checks the page's site; typed here, it would go to whatever site
/// the window shows.
const BROWSERS: &[&str] = &[
    "firefox",
    "firefox-esr",
    "navigator",
    "librewolf",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "chrome",
    "brave-browser",
    "microsoft-edge",
    "vivaldi-stable",
    "opera",
    "epiphany",
    "falkon",
    "qutebrowser",
    "midori",
];

/// A window as the model is told of it, its place in screenshot pixels.
#[derive(Debug, Clone)]
struct Window {
    id: String,
    app: String,
    classes: Vec<String>,
    title: String,
    pid: i32,
    /// On the screen, in its own pixels.
    at: (i32, i32),
    /// In screenshot pixels.
    place: (i32, i32, i32, i32),
    hidden: bool,
    /// What the app leaves empty for its shadow at the left and the top.
    shadow: (i32, i32),
}

async fn active_window() -> Option<String> {
    let id = text(&["xdotool", "getactivewindow"]).await;
    (!id.is_empty()).then_some(id)
}

/// The window that has the keyboard focus, and its class names (WM_CLASS, lower-cased).
async fn focused_window() -> anyhow::Result<(String, Vec<String>)> {
    let id = match active_window().await {
        Some(id) => id,
        None => String::from_utf8_lossy(&sh(&["xdotool", "getwindowfocus"]).await?).trim().to_string(),
    };
    // WM_CLASS(STRING) = "Navigator", "firefox-esr"
    let prop = text(&["xprop", "-id", &id, "WM_CLASS"]).await;
    Ok((id, window_classes(&prop)))
}

fn window_classes(prop: &str) -> Vec<String> {
    prop.split_once('=')
        .map(|(_, v)| {
            v.split(',').map(|c| c.trim().trim_matches('"').to_ascii_lowercase()).filter(|c| !c.is_empty()).collect()
        })
        .unwrap_or_default()
}

/// How far in from its window an app that draws its own shadow begins, from
/// `_GTK_FRAME_EXTENTS(CARDINAL) = left, right, top, bottom`.
fn shadow(prop: &str) -> (i32, i32) {
    let v: Vec<i32> = prop.rsplit('=').next().unwrap_or("").split(',').filter_map(|n| n.trim().parse().ok()).collect();
    if let [left, _, top, _] = v[..] {
        (left, top)
    } else {
        (0, 0)
    }
}

fn is_browser(classes: &[String]) -> bool {
    classes.iter().any(|c| BROWSERS.contains(&c.as_str()))
}

async fn window(id: &str, screen: Screen) -> Window {
    let props = ["xprop", "-id", id, "WM_CLASS", "_NET_WM_PID", "_NET_WM_STATE", "_GTK_FRAME_EXTENTS"];
    let (title, geo) = (["xdotool", "getwindowname", id], ["xdotool", "getwindowgeometry", "--shell", id]);
    let (props, title, geo) = tokio::join!(text(&props), text(&title), text(&geo));
    let line = |k: &str| props.lines().find(|l| l.starts_with(k)).unwrap_or("").to_string();
    let n = |k: &str| geo.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse::<i32>().ok());
    let classes = window_classes(&line("WM_CLASS"));
    let at = (n("X=").unwrap_or(0), n("Y=").unwrap_or(0));
    let ((x, y), (w, h)) =
        (screen.to_shot(at.0, at.1), screen.to_shot(n("WIDTH=").unwrap_or(0), n("HEIGHT=").unwrap_or(0)));
    Window {
        id: id.to_string(),
        app: classes.last().cloned().unwrap_or_else(|| "?".into()),
        classes,
        title: title.chars().take(200).collect(),
        pid: line("_NET_WM_PID").rsplit('=').next().and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        at,
        place: (x, y, w, h),
        hidden: line("_NET_WM_STATE").contains("_HIDDEN"),
        shadow: shadow(&line("_GTK_FRAME_EXTENTS")),
    }
}

/// The ids in a window-list property of the root window, bottom window first.
fn window_ids(prop: &str) -> Vec<String> {
    let list = prop.split_once('#').map_or("", |(_, l)| l);
    let hex = |s: &str| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
    list.split(',').filter_map(hex).map(|n| n.to_string()).collect()
}

/// The windows people see in a task list, the front one first.
async fn windows(screen: Screen) -> anyhow::Result<Vec<Window>> {
    let mut ids = window_ids(&text(&["xprop", "-root", "_NET_CLIENT_LIST_STACKING"]).await);
    if ids.is_empty() {
        ids = window_ids(&text(&["xprop", "-root", "_NET_CLIENT_LIST"]).await);
    }
    ids.reverse();
    ids.truncate(60);
    Ok(futures::future::join_all(ids.iter().map(|id| window(id, screen))).await)
}

fn window_line(w: &Window, active: Option<&str>) -> String {
    let (x, y, wd, ht) = w.place;
    let mark = match (active == Some(w.id.as_str()), w.hidden) {
        (true, _) => " (active)",
        (_, true) => " (minimized)",
        _ => "",
    };
    format!("{} {} {:?} at ({x}, {y}) {wd}x{ht}{mark}", w.id, w.app, w.title)
}

async fn window_list(screen: Screen) -> anyhow::Result<String> {
    let active = active_window().await;
    let all = windows(screen).await?;
    if all.is_empty() {
        return Ok("no windows are open".into());
    }
    let lines: Vec<String> = all.iter().map(|w| window_line(w, active.as_deref())).collect();
    Ok(format!("windows, front first:\n{}", lines.join("\n")))
}

/// Brings the window with this id, or whose title or app has this text, to the front.
async fn focus_window(name: &str, screen: Screen) -> anyhow::Result<String> {
    let want = name.trim().to_lowercase();
    let all = windows(screen).await?;
    let id = want.strip_prefix("0x").and_then(|h| u64::from_str_radix(h, 16).ok()).map(|n| n.to_string());
    let id = id.unwrap_or_else(|| want.clone());
    let found: Vec<&Window> = match all.iter().find(|w| w.id == id) {
        Some(w) => vec![w],
        None => all
            .iter()
            .filter(|w| !want.is_empty() && (w.title.to_lowercase().contains(&want) || w.app.contains(&want)))
            .collect(),
    };
    let w = match found[..] {
        [w] => w,
        [] if all.is_empty() => anyhow::bail!("no windows are open"),
        [] => {
            let lines: Vec<String> = all.iter().map(|w| window_line(w, None)).collect();
            anyhow::bail!("no window matches {name:?}. Open:\n{}", lines.join("\n"))
        }
        _ => {
            let lines: Vec<String> = found.iter().map(|w| window_line(w, None)).collect();
            anyhow::bail!("{} windows match {name:?}; give the id of one:\n{}", found.len(), lines.join("\n"))
        }
    };
    sh(&["xdotool", "windowactivate", &w.id]).await?;
    for _ in 0..20 {
        if active_window().await.as_deref() == Some(w.id.as_str()) {
            return Ok(format!("{} {:?} is in front", w.app, w.title));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    anyhow::bail!("the window {:?} did not come to the front", w.title)
}

// --- The accessibility tree

/// Where apps publish their accessibility trees: the desktop's session noted it on the
/// root window, as this daemon is not a part of that session.
async fn accessibility_bus() -> Option<String> {
    if std::env::var_os("AT_SPI_BUS_ADDRESS").is_some() {
        return None;
    }
    // AT_SPI_BUS(STRING) = "unix:path=/run/user/1000/at-spi/bus_1,guid=…"
    let prop = tokio::process::Command::new("xprop").args(["-root", "AT_SPI_BUS"]).output().await.ok()?;
    let prop = String::from_utf8_lossy(&prop.stdout).to_string();
    Some(prop.split_once('=')?.1.trim().trim_matches('"').to_string())
}

/// Marks of the secrets typed here. Toolkits do not all tell a password field from
/// others, so a field that holds one of these is known by its text.
static FILLED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

fn mark_of(text: &str) -> u64 {
    use std::hash::BuildHasher;
    static KEY: std::sync::OnceLock<std::hash::RandomState> = std::sync::OnceLock::new();
    // As elements.py prints a field: one line, 200 characters at most.
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > 200 {
        line = line.chars().take(199).chain(['…']).collect();
    }
    KEY.get_or_init(Default::default).hash_one(line)
}

fn remember_filled(text: &str) {
    let mut all = FILLED.lock().unwrap();
    let mark = mark_of(text);
    if !all.contains(&mark) {
        all.push(mark);
    }
}

/// A control's line without the secret its field holds.
fn without_secret(line: &str) -> String {
    match line.split_once("): ") {
        Some((control, value)) if FILLED.lock().unwrap().contains(&mark_of(value)) => format!("{control}): (filled)"),
        _ => line.to_string(),
    }
}

/// Whether a control's line has all the words, its place on the screen aside.
fn has_words(line: &str, words: &[String]) -> bool {
    let (control, value) = line.split_once("): ").unwrap_or((line.trim_end_matches(')'), ""));
    let name = control.rfind(" (").map_or(control, |i| &control[..i]);
    let text = format!("{name}\n{value}").to_lowercase();
    words.iter().all(|w| text.contains(w))
}

async fn elements(query: Option<&str>, screen: Screen) -> anyhow::Result<String> {
    let id = active_window().await.ok_or_else(|| anyhow::anyhow!("no window is active; use focus_window first"))?;
    let w = window(&id, screen).await;
    if is_browser(&w.classes) {
        anyhow::bail!("the active window is a web browser; read its page with the browser tool's snapshot");
    }
    let (x, y) = ((w.at.0 + w.shadow.0).to_string(), (w.at.1 + w.shadow.1).to_string());
    let (pid, scale) = (w.pid.to_string(), screen.scale.to_string());
    // The distribution's Python is the one its packages (python3-gi) are for.
    let python =
        ["/usr/bin/python3", "python3"].into_iter().find(|p| !p.contains('/') || std::path::Path::new(p).exists());
    let r = exec(&[python.unwrap_or("python3"), "-c", ELEMENTS_PY, &pid, &x, &y, &scale], None, Duration::ZERO).await?;
    let head = format!("{} {:?}", w.app, w.title);
    if r.code != Some(0) {
        let why = r.err.lines().last().unwrap_or("no accessibility tree").to_string();
        anyhow::bail!("cannot list the controls of {head}: {why}. Work from screenshots and zoom instead");
    }
    // Secrets go first, so that query cannot be used to guess them.
    let words: Vec<String> = query.unwrap_or("").to_lowercase().split_whitespace().map(String::from).collect();
    let list: Vec<String> = String::from_utf8_lossy(&r.out)
        .lines()
        .filter(|l| !l.is_empty())
        .map(without_secret)
        .filter(|l| l.starts_with('…') || has_words(l, &words))
        .collect();
    if !list.iter().any(|l| !l.starts_with('…')) {
        return Ok(match query.filter(|q| !q.trim().is_empty()) {
            Some(q) => format!("no control of {head} matches {q:?}"),
            None => format!("{head} tells of no controls; work from screenshots and zoom instead"),
        });
    }
    let mut out = format!("controls of {head}, with where to click them:");
    for (i, line) in list.iter().enumerate() {
        if out.len() + line.len() > MAX_ELEMENTS {
            out.push_str(&format!("\n… {} more; narrow it with query", list.len() - i));
            break;
        }
        out.push('\n');
        out.push_str(line);
    }
    Ok(out)
}

// --- Actions

/// Clicks (x, y) and types `text` into the window that then has focus, from stdin so it
/// shows on no command line. Refuses browser windows, and fails when the focus moved to
/// another window while it typed.
async fn fill(x: i32, y: i32, text: &str) -> anyhow::Result<String> {
    let screen = Screen::get().await?;
    move_to(screen.point(x, y)?).await?;
    sh(&["xdotool", "click", "1"]).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (window, classes) = focused_window().await?;
    if classes.is_empty() {
        anyhow::bail!("cannot tell which app has the focus at ({x}, {y}), so the secret was not typed");
    }
    if is_browser(&classes) {
        anyhow::bail!(
            "({x}, {y}) is in a web browser window; type secrets into web pages with the browser's fill (a CSS selector), which checks the page's site"
        );
    }
    remember_filled(text);
    type_text(text, "40").await?;
    let (after, _) = focused_window().await?;
    if after != window {
        anyhow::bail!("another window took the focus while the secret was typed; part of it may have gone there");
    }
    let app = classes.last().cloned().unwrap_or_else(|| "the focused window".into());
    Ok(format!("filled ({x}, {y}) in {app}"))
}

/// A part of the screen, enlarged up to four times.
async fn zoom(screen: Screen, (x, y): (i32, i32), (to_x, to_y): (i32, i32)) -> anyhow::Result<VmOutput> {
    let (w, h) = screen.shot();
    let (l, r) = (x.min(to_x).clamp(0, w), x.max(to_x).clamp(0, w));
    let (t, b) = (y.min(to_y).clamp(0, h), y.max(to_y).clamp(0, h));
    if r - l < 4 || b - t < 4 {
        anyhow::bail!("the region ({x}, {y}) to ({to_x}, {to_y}) is too small or off the screen ({w}x{h}); give two opposite corners");
    }
    let n = |v: i32| (f64::from(v) / screen.scale).round() as i32;
    let (cw, ch) = (n(r) - n(l), n(b) - n(t));
    let times = (MAX_EDGE / f64::from(cw.max(ch))).min(4.0);
    let crop = format!("{cw}x{ch}+{}+{}", n(l), n(t));
    let size = format!("{}x{}!", (f64::from(cw) * times).round(), (f64::from(ch) * times).round());
    let png =
        sh(&["import", "-silent", "-window", "root", "-crop", &crop, "+repage", "-resize", &size, "-strip", "png:-"])
            .await?;
    let times = f64::from(cw) * times / f64::from(r - l);
    Ok(VmOutput {
        text: format!(
            "({l}, {t}) to ({r}, {b}) of the screen, {times:.1} times as large. Clicks still take coordinates of the whole screenshot: ({l}, {t}) plus the place in this picture divided by {times:.1}."
        ),
        images: vec![image(&png)],
        ..Default::default()
    })
}

async fn click(at: Option<(i32, i32)>, button: &str, count: u32, modifiers: &str) -> anyhow::Result<()> {
    if let Some(p) = at {
        move_to(p).await?;
    }
    let mods: Vec<String> = modifiers.split('+').map(str::trim).filter(|m| !m.is_empty()).map(keysym).collect();
    if let Some(m) = mods.iter().find(|m| !["ctrl", "shift", "alt", "super"].contains(&m.as_str())) {
        anyhow::bail!("{m:?} is not a modifier key; use ctrl, shift, alt or super");
    }
    let count = count.clamp(1, 3).to_string();
    let mut args = vec!["xdotool"];
    for m in &mods {
        args.extend(["keydown", m]);
    }
    args.extend(["click", "--repeat", &count, "--delay", "80", button]);
    // One command, so that nothing comes between the press of a modifier and its release.
    for m in mods.iter().rev() {
        args.extend(["keyup", m]);
    }
    sh(&args).await.map(drop)
}

/// Moves with the button held in small steps, as apps tell a drag from a click by them.
async fn drag(from: (i32, i32), to: (i32, i32)) -> anyhow::Result<()> {
    move_to(from).await?;
    let steps = (f64::from(to.0 - from.0).hypot(f64::from(to.1 - from.1)) / 15.0).clamp(8.0, 60.0) as i32;
    let mut args: Vec<String> = ["xdotool", "mousedown", "1", "sleep", "0.15"].map(String::from).to_vec();
    for i in 1..=steps {
        let n = |a: i32, b: i32| a + (b - a) * i / steps;
        args.extend(["mousemove".into(), n(from.0, to.0).to_string(), n(from.1, to.1).to_string()]);
        args.extend(["sleep".into(), "0.012".into()]);
    }
    args.extend(["sleep", "0.15", "mouseup", "1"].map(String::from));
    sh(&args.iter().map(String::as_str).collect::<Vec<_>>()).await.map(drop)
}

pub async fn run(action: DesktopAction) -> anyhow::Result<VmOutput> {
    // No screenshot: the agent takes one when it wants to see the field.
    if let DesktopAction::Fill { x, y, text } = &action {
        return Ok(VmOutput::text(fill(*x, *y, text).await?));
    }
    let screen = Screen::get().await?;
    let spot = |x: Option<i32>, y: Option<i32>| match (x, y) {
        (Some(x), Some(y)) => screen.point(x, y).map(Some),
        (None, None) => Ok(None),
        _ => Err(anyhow::anyhow!("give both x and y, or neither to act where the pointer is")),
    };
    let named = |x: Option<i32>, y: Option<i32>| match (x, y) {
        (Some(x), Some(y)) => format!("({x}, {y})"),
        _ => "where the pointer is".to_string(),
    };
    let summary = match &action {
        DesktopAction::Fill { .. } => unreachable!("handled above"),
        DesktopAction::Screenshot => {
            let (image, _) = look(screen).await?;
            return Ok(VmOutput { text: state(screen).await, images: vec![image], ..Default::default() });
        }
        DesktopAction::Zoom { x, y, to_x, to_y } => return zoom(screen, (*x, *y), (*to_x, *to_y)).await,
        DesktopAction::Windows => return Ok(VmOutput::text(window_list(screen).await?)),
        DesktopAction::Elements { query } => return Ok(VmOutput::text(elements(query.as_deref(), screen).await?)),
        DesktopAction::Click { x, y, button, double } => {
            let count = if *double { 2 } else { 1 };
            click(Some(screen.point(*x, *y)?), button_code(button.as_deref())?, count, "").await?;
            format!("clicked ({x}, {y})")
        }
        DesktopAction::ClickWith { x, y, button, count, modifiers } => {
            let mods = modifiers.as_deref().unwrap_or("");
            click(spot(*x, *y)?, button_code(button.as_deref())?, *count, mods).await?;
            let times = ["", "", "double-", "triple-"][(*count).min(3) as usize];
            let with = if mods.is_empty() { String::new() } else { format!(" with {mods} held") };
            format!("{times}clicked {}{with}", named(*x, *y))
        }
        DesktopAction::MouseMove { x, y } => {
            move_to(screen.point(*x, *y)?).await?;
            format!("moved to ({x}, {y})")
        }
        DesktopAction::MouseButton { down, x, y } => {
            if let Some(p) = spot(*x, *y)? {
                move_to(p).await?;
            }
            sh(&["xdotool", if *down { "mousedown" } else { "mouseup" }, "1"]).await?;
            format!("{} the left button {}", if *down { "pressed" } else { "released" }, named(*x, *y))
        }
        DesktopAction::Drag { from_x, from_y, to_x, to_y } => {
            drag(screen.point(*from_x, *from_y)?, screen.point(*to_x, *to_y)?).await?;
            format!("dragged ({from_x}, {from_y}) -> ({to_x}, {to_y})")
        }
        DesktopAction::Type { text } => {
            type_text(text, "12").await?;
            format!("typed {} characters", text.chars().count())
        }
        DesktopAction::Key { keys: k } => {
            let all = combos(k);
            if all.is_empty() {
                anyhow::bail!("keys is empty");
            }
            let mut args = vec!["xdotool", "key", "--delay", "40", "--"];
            args.extend(all.iter().map(String::as_str));
            keys(&args, Duration::from_millis(all.len() as u64 * 100)).await?;
            format!("pressed {}", all.join(" "))
        }
        DesktopAction::HoldKey { keys: k, ms } => {
            let k = combo(k.trim());
            let ms = (*ms).min(MAX_HOLD);
            let secs = format!("{:.3}", ms as f64 / 1000.0);
            let args = ["xdotool", "keydown", "--", &k, "sleep", &secs, "keyup", "--", &k];
            keys(&args, Duration::from_millis(ms)).await?;
            format!("held {k} for {ms} ms")
        }
        DesktopAction::Scroll { x, y, direction, amount } => {
            let b = match direction.as_str() {
                "up" => "4",
                "down" => "5",
                "left" => "6",
                "right" => "7",
                d => anyhow::bail!("unknown scroll direction {d:?}; use up, down, left or right"),
            };
            let n = amount.unwrap_or(3).clamp(1, 100).to_string();
            move_to(screen.point(*x, *y)?).await?;
            sh(&["xdotool", "click", "--repeat", &n, "--delay", "30", b]).await?;
            format!("scrolled {direction} x{n}")
        }
        DesktopAction::FocusWindow { window } => focus_window(window, screen).await?,
    };
    // Give the UI a moment to begin, then show the model what came of it.
    tokio::time::sleep(Duration::from_millis(250)).await;
    let (images, note) = match look(screen).await {
        Ok((image, true)) => (vec![image], ""),
        Ok((image, false)) => (vec![image], "\nThe screen looks the same as before."),
        Err(e) => {
            tracing::warn!("cannot take a screenshot: {e:#}");
            (Vec::new(), "\n(no screenshot could be taken)")
        }
    };
    Ok(VmOutput { text: format!("{summary}{note}\n{}", state(screen).await), images, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filled_secrets_are_not_listed() {
        remember_filled("pa ss\n1234");
        assert_eq!(without_secret("text \"Login\" (10, 20): pa ss 1234"), "text \"Login\" (10, 20): (filled)");
        assert_eq!(without_secret("text \"Login\" (10, 20): kim"), "text \"Login\" (10, 20): kim");
        assert_eq!(without_secret("push button \"OK\" (10, 20)"), "push button \"OK\" (10, 20)");
        remember_filled(&"x".repeat(300));
        assert!(without_secret(&format!("text (1, 2): {}…", "x".repeat(199))).ends_with("(filled)"));
    }

    #[test]
    fn controls_are_found_by_their_words_not_their_place() {
        let has = |line: &str, w: &str| has_words(line, &[w.to_string()]);
        assert!(has("push button \"7\" (508, 482)", "7") && !has("push button \"8\" (576, 482)", "7"));
        assert!(has("text \"Name (full)\" [focused] (10, 20): Kim", "kim"));
        assert!(has("text \"Name (full)\" [focused] (10, 20): Kim", "(full)"));
        assert!(!has("menu \"File\" (24, 42)", "24"));
    }

    #[test]
    fn shadows_are_read_from_the_window() {
        assert_eq!(shadow("_GTK_FRAME_EXTENTS(CARDINAL) = 61, 62, 55, 67"), (61, 55));
        assert_eq!(shadow("_GTK_FRAME_EXTENTS:  not found."), (0, 0));
    }

    #[test]
    fn browser_windows_are_known_by_class() {
        let c = window_classes(r#"WM_CLASS(STRING) = "Navigator", "firefox-esr""#);
        assert_eq!(c, ["navigator", "firefox-esr"]);
        assert!(is_browser(&c));
        let c = window_classes(r#"WM_CLASS(STRING) = "xfce4-terminal", "Xfce4-terminal""#);
        assert!(!is_browser(&c));
        assert!(window_classes("WM_CLASS:  not found.").is_empty());
    }

    #[test]
    fn points_of_a_smaller_screenshot_map_back_to_the_screen() {
        let small = Screen::new(1280, 800);
        assert_eq!((small.shot(), small.point(1279, 799).unwrap()), ((1280, 800), (1279, 799)));
        assert!(small.point(1280, 5).is_err());
        assert!(small.point(-1, 5).is_err());
        let large = Screen::new(3840, 2160);
        assert_eq!(large.shot(), (1568, 882));
        let (x, y) = large.point(1567, 881).unwrap();
        assert!(x < 3840 && x > 3835 && y < 2160 && y > 2155, "{x} {y}");
        // There and back again.
        for p in [(0, 0), (100, 300), (784, 441), (1567, 881)] {
            let (x, y) = large.point(p.0, p.1).unwrap();
            assert_eq!(large.to_shot(x, y), p);
        }
    }

    #[test]
    fn key_names_become_keysyms() {
        assert_eq!(combo("Control+Shift+t"), "ctrl+shift+t");
        assert_eq!(combo("cmd+Enter"), "super+Return");
        assert_eq!(combo("ctrl++"), "ctrl+plus");
        assert_eq!(combo("+"), "plus");
        assert_eq!(combo("ctrl+-"), "ctrl+minus");
        assert_eq!(combo("f5"), "F5");
        assert_eq!(combo("A"), "A");
        assert_eq!(combo("한"), "UD55C");
        // Names xdotool knows itself stay as they are.
        assert_eq!(combo("XF86AudioPlay"), "XF86AudioPlay");
        assert_eq!(combos("ctrl+a ArrowUp Page Down"), ["ctrl+a", "Up", "Page_Down"]);
    }

    #[test]
    fn window_lists_are_read_from_the_root_window() {
        let prop = "_NET_CLIENT_LIST_STACKING(WINDOW): window id # 0x1400003, 0x2a00007";
        assert_eq!(window_ids(prop), ["20971523", "44040199"]);
        assert!(window_ids("_NET_CLIENT_LIST_STACKING:  not found.").is_empty());
    }
}
