//! The `browser` and `computer` tools: what the model is told of them, and how its
//! arguments become requests to the computer.
//!
//! The model gets one flat set of arguments per tool; the computer gets typed actions.
//! What computers could do from the start is sent as it always was, so ones with an
//! older image go on working; anything newer needs a node that knows it.
use super::vault::require_feature;
use crate::{state::AppState, vmops};
use gx_proto::{
    node::{FEATURE_FRAMES_DESKTOP_FILL, FEATURE_GUI_TOOLS},
    vm::{BrowserAction, DesktopAction, Spot, VmOutput, VmRequest},
};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

pub const BROWSER: &str = "browser";
pub const COMPUTER: &str = "computer";

/// The longest a `wait` lasts, in seconds.
const MAX_WAIT: f64 = 60.0;
/// The longest a key is held.
const MAX_HOLD: f64 = 30.0;

const BROWSER_ACTIONS: &[&str] = &[
    "navigate",
    "snapshot",
    "click",
    "type",
    "press",
    "select",
    "hover",
    "drag",
    "scroll",
    "wait",
    "upload",
    "dialog",
    "screenshot",
    "get_text",
    "eval",
    "back",
    "forward",
    "reload",
    "tabs",
    "new_tab",
    "switch_tab",
    "close_tab",
    "console",
    "network",
];

const COMPUTER_ACTIONS: &[&str] = &[
    "screenshot",
    "click",
    "double_click",
    "triple_click",
    "right_click",
    "middle_click",
    "mouse_move",
    "drag",
    "mouse_down",
    "mouse_up",
    "type",
    "key",
    "hold_key",
    "scroll",
    "wait",
    "zoom",
    "elements",
    "windows",
    "focus_window",
];

pub fn browser_spec() -> (&'static str, String, Value) {
    let description = "Control a Firefox browser on the computer. Its tabs, pages and sign-ins stay between calls.

Read a page:
- navigate(url) opens it and returns a snapshot: an outline of its text and controls, where every control has a ref such as e12. Of a long page you get what is on screen.
- snapshot reads the page as it is now. Narrow a long one with query (words a line must have), interactive=true (controls only), selector (one part of the page) or offset (the first line to return).
- get_text(selector?, offset?) returns plain text, for reading an article. screenshot shows the layout; with labels=true it draws the refs on the controls, with selector it shows that element only.

Act on it, with a ref as selector (a CSS selector works too):
- click(selector; button, count=2 for a double click, modifiers such as Control), type(selector, text; clear=true replaces what is in the field, submit=true presses Enter after; without selector it types where the focus is), select(selector, values) for a drop-down, press(key: Enter, Escape, Control+a, ...), hover(selector), drag(selector, to_selector), upload(selector, paths of files on the computer), scroll(direction, amount in screens; or only selector, to bring it into view).
- For what has no ref, such as a canvas or a map, click, hover and drag take x and y (to_x, to_y) as seen in a screenshot.
- wait(text, gone, selector or url; seconds) waits until the text is there, the text in gone is not, or the address contains url.
- dialog(accept, text) answers a confirm or prompt the page is waiting on.
- back, forward, reload; tabs, new_tab(url), switch_tab(tab), close_tab(tab); eval(script) runs JavaScript; console and network(query) show what the page logged and requested, for finding out why it does not work.

An action waits for the page to settle and returns what changed, so act on that instead of taking a snapshot after every step. A ref lasts as long as its element; when one fails as gone, take a new snapshot. A link that opens a tab takes you there. Downloads are saved in ~/Downloads. Refs also reach into iframes; with a CSS selector, name the iframe in frame.";
    let schema = json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": BROWSER_ACTIONS },
            "url": { "type": "string", "description": "navigate, new_tab: the address. wait: a part of the address to wait for." },
            "selector": { "type": "string", "description": "The element: a ref from a snapshot (e12) or a CSS selector." },
            "text": { "type": "string", "description": "type: what to type. dialog: the answer to a prompt. wait: text to wait for." },
            "clear": { "type": "boolean", "description": "type: replace what is in the field." },
            "submit": { "type": "boolean", "description": "type: press Enter after." },
            "key": { "type": "string", "description": "press: a key or combination, e.g. Enter, ArrowDown, Control+Shift+k." },
            "values": { "type": "array", "items": { "type": "string" }, "description": "select: the options to choose, by text or value." },
            "x": { "type": "number", "description": "click, hover, drag: a point in the page's viewport, as in a screenshot, instead of selector." },
            "y": { "type": "number" },
            "to_selector": { "type": "string", "description": "drag: the element to drop on." },
            "to_x": { "type": "number", "description": "drag: the point to drop at, instead of to_selector." },
            "to_y": { "type": "number" },
            "button": { "type": "string", "enum": ["left", "middle", "right"] },
            "count": { "type": "integer", "description": "click: 2 for a double click, 3 for a triple click." },
            "modifiers": { "type": "string", "description": "click: keys to hold, e.g. Control or Control+Shift." },
            "direction": { "type": "string", "enum": ["up", "down", "left", "right", "top", "bottom"], "description": "scroll: which way; with selector, inside that element." },
            "amount": { "type": "number", "description": "scroll: how many screens, default just under one." },
            "gone": { "type": "string", "description": "wait: text that must no longer be on the page." },
            "seconds": { "type": "number", "description": "wait: how long at most (default 10), or how long when nothing else is given; up to 60." },
            "paths": { "type": "array", "items": { "type": "string" }, "description": "upload: files on the computer." },
            "accept": { "type": "boolean", "description": "dialog: true for OK, false for Cancel." },
            "script": { "type": "string", "description": "eval: JavaScript; the value of the last expression comes back." },
            "query": { "type": "string", "description": "snapshot, console, network: only lines with all these words." },
            "interactive": { "type": "boolean", "description": "snapshot: only controls." },
            "offset": { "type": "integer", "description": "snapshot: the first line. get_text: the first byte." },
            "labels": { "type": "boolean", "description": "screenshot: draw the refs on the controls." },
            "tab": { "type": "string", "description": "switch_tab, close_tab: a tab as tabs lists it, e.g. t2. close_tab without it closes the current one." },
            "frame": { "type": "string", "description": "The iframe a CSS selector is in: the iframe's own CSS selector, or outer >> inner for one inside another. Refs do not need it." }
        },
        "required": ["action"],
        "additionalProperties": false
    });
    (BROWSER, description.into(), schema)
}

pub fn computer_spec(browser: bool) -> (&'static str, String, Value) {
    let pages = if browser { " For web pages use the browser tool, which is quicker and surer." } else { "" };
    let description = format!(
        "Use the computer's graphical desktop: any app with a window. Start with a screenshot. Every action that changes something returns a new one, taken once the screen stands still, so look at it before the next step; it also says when the screen looks the same as before, which mostly means a click missed. Coordinates are pixels of the latest full screenshot.{pages}

- Mouse: click, double_click, triple_click, right_click, middle_click(x, y; modifiers to hold, e.g. ctrl), mouse_move(x, y), drag(x, y, to_x, to_y), scroll(x, y, direction, amount in wheel steps). mouse_down and mouse_up press and let go for drags with stops on the way.
- Keyboard: type(text) into what has the focus, key(keys: Return, ctrl+s, alt+Tab; several with spaces between are pressed in turn), hold_key(keys, seconds).
- elements lists the controls of the active window from its accessibility tree, each with the point to click: surer than judging a place by eye, where the app has such a tree. query keeps the lines with those words.
- zoom(x, y, to_x, to_y) shows a part of the screen enlarged, for small text.
- windows lists the open windows; focus_window(window) brings one to the front, by id or a part of its title.
- wait(seconds) lets something finish, then returns a screenshot.

Keys and menus are often surer than small buttons."
    );
    let schema = json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": COMPUTER_ACTIONS },
            "x": { "type": "integer" },
            "y": { "type": "integer" },
            "to_x": { "type": "integer", "description": "drag: where to let go. zoom: the opposite corner." },
            "to_y": { "type": "integer" },
            "text": { "type": "string", "description": "type: what to type; a newline presses Return." },
            "keys": { "type": "string", "description": "key, hold_key: e.g. Return, ctrl+l, Page_Down." },
            "modifiers": { "type": "string", "description": "Clicks: keys to hold, e.g. ctrl or ctrl+shift." },
            "direction": { "type": "string", "enum": ["up", "down", "left", "right"] },
            "amount": { "type": "integer", "description": "scroll: wheel steps, default 3." },
            "seconds": { "type": "number", "description": "wait (up to 60), hold_key (up to 30): how long." },
            "query": { "type": "string", "description": "elements: only controls whose line has all these words." },
            "window": { "type": "string", "description": "focus_window: an id from windows, or a part of a window's title or app name." }
        },
        "required": ["action"],
        "additionalProperties": false
    });
    (COMPUTER, description, schema)
}

/// Whether a call acts on the screen or the browser of a computer. Such calls of one turn
/// run one after another, as each builds on what the one before it left.
pub fn on_screen(tool: &str, input: &Value) -> bool {
    match tool {
        BROWSER | COMPUTER => true,
        "credentials" => matches!(input["action"].as_str(), Some("fill" | "passkey" | "generate")),
        _ => false,
    }
}

/// What may run side by side of a turn's calls, each given with the computer whose screen
/// it acts on and returned with its place in the turn: the calls on one screen are one
/// chain, to run in order, and any other call is a chain of its own.
pub fn chains<T>(calls: Vec<(Option<Uuid>, T)>) -> Vec<Vec<(usize, T)>> {
    let mut chains: Vec<(Option<Uuid>, Vec<(usize, T)>)> = Vec::new();
    for (i, (screen, call)) in calls.into_iter().enumerate() {
        match chains.iter_mut().find(|(s, _)| screen.is_some() && *s == screen) {
            Some((_, chain)) => chain.push((i, call)),
            None => chains.push((screen, vec![(i, call)])),
        }
    }
    chains.into_iter().map(|(_, chain)| chain).collect()
}

/// Why the calls of a turn after a failed one on the same screen are not run.
pub const AFTER_FAILURE: &str = "Not run: an earlier call of this turn on the same screen failed, so what this one was meant for may not be there. Look at that error and the state of the screen first.";

// --- Arguments

/// Models mix up numbers and strings; both are taken for either.
fn number(a: &Value, k: &str) -> Option<f64> {
    a[k].as_f64().or_else(|| a[k].as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

fn flag(a: &Value, k: &str) -> bool {
    a[k].as_bool().unwrap_or_else(|| a[k].as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")))
}

/// The text of an argument as it is, empty or not.
fn raw(a: &Value, k: &str) -> Option<String> {
    a[k].as_str().map(String::from).or_else(|| a[k].is_number().then(|| a[k].to_string()))
}

fn word(a: &Value, k: &str) -> Option<String> {
    raw(a, k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn list(a: &Value, k: &str) -> Vec<String> {
    match &a[k] {
        Value::Array(v) => {
            v.iter().filter_map(|i| i.as_str().map(String::from).or_else(|| Some(i.to_string()))).collect()
        }
        Value::String(s) => vec![s.clone()],
        Value::Number(n) => vec![n.to_string()],
        _ => Vec::new(),
    }
}

fn need<T>(v: Option<T>, action: &str, what: &str) -> Result<T, String> {
    v.ok_or_else(|| format!("{action} needs {what}"))
}

fn millis(a: &Value, max: f64) -> Option<u64> {
    number(a, "seconds").map(|s| (s.clamp(0.0, max) * 1000.0) as u64)
}

// --- The browser

const ELEMENT: &str = "selector: a ref from a snapshot (e12) or a CSS selector";

pub fn browser_action(a: &Value) -> Result<BrowserAction, String> {
    use BrowserAction as B;
    let action = a["action"].as_str().unwrap_or("").trim();
    let selector = word(a, "selector").or_else(|| word(a, "ref"));
    let frame = word(a, "frame");
    let element = || need(selector.clone(), action, ELEMENT);
    let spot = |selector: Option<String>, x: &str, y: &str| match (selector, number(a, x), number(a, y)) {
        (Some(s), _, _) => Some(Spot { selector: Some(s), ..Spot::default() }),
        (None, Some(x), Some(y)) => Some(Spot { selector: None, x: Some(x), y: Some(y) }),
        _ => None,
    };
    let at = || need(spot(selector.clone(), "x", "y"), action, "selector (a ref such as e12), or x and y");
    Ok(match action {
        "navigate" => B::Navigate { url: need(word(a, "url"), action, "url")? },
        "snapshot" => B::Snapshot {
            selector,
            query: word(a, "query"),
            interactive: flag(a, "interactive"),
            offset: number(a, "offset").unwrap_or(0.0).max(0.0) as usize,
            frame,
        },
        "click" => {
            let at = at()?;
            let button = word(a, "button").filter(|b| b != "left");
            let count = number(a, "count").unwrap_or(1.0).clamp(1.0, 3.0) as u32;
            let modifiers = word(a, "modifiers");
            match at.selector {
                Some(selector) if button.is_none() && count == 1 && modifiers.is_none() => B::Click { selector, frame },
                _ => B::ClickWith { at, button, count, modifiers, frame },
            }
        }
        "type" => {
            let (clear, submit) = (flag(a, "clear"), flag(a, "submit"));
            let text = raw(a, "text").or_else(|| clear.then(String::new));
            let text = need(text, action, "text")?;
            match selector {
                Some(selector) if !clear && !submit => B::Type { selector, text, frame },
                s => B::TypeWith { selector: s.unwrap_or_default(), text, clear, submit, frame },
            }
        }
        "press" => B::Press { key: need(word(a, "key"), action, "key, e.g. Enter")?, frame },
        "select" => {
            let values = list(a, "values");
            if values.is_empty() {
                return Err("select needs values: the options to choose, by text or value".into());
            }
            B::Select { selector: element()?, values, frame }
        }
        "hover" => B::Hover { at: at()?, frame },
        "drag" => {
            let to = spot(word(a, "to_selector").or_else(|| word(a, "to_ref")), "to_x", "to_y");
            B::Drag { from: at()?, to: need(to, action, "to_selector, or to_x and to_y")?, frame }
        }
        "scroll" => {
            let direction = word(a, "direction");
            if direction.is_none() && selector.is_none() {
                return Err("scroll needs direction, or selector to bring an element into view".into());
            }
            B::Scroll { selector, direction, amount: number(a, "amount"), frame }
        }
        "wait" => B::Wait {
            text: word(a, "text"),
            gone: word(a, "gone"),
            selector,
            url: word(a, "url"),
            ms: millis(a, MAX_WAIT),
            frame,
        },
        "upload" => {
            let paths = list(a, "paths");
            if paths.is_empty() {
                return Err("upload needs paths: files on the computer".into());
            }
            B::Upload { selector: element()?, paths, frame }
        }
        "dialog" => {
            if a["accept"].is_null() {
                return Err("dialog needs accept: true for OK, false for Cancel".into());
            }
            B::Dialog { accept: flag(a, "accept"), text: raw(a, "text") }
        }
        "screenshot" if selector.is_none() && !flag(a, "labels") => B::Screenshot,
        "screenshot" => B::ScreenshotWith { selector, labels: flag(a, "labels"), frame },
        "get_text" => match number(a, "offset").unwrap_or(0.0).max(0.0) as usize {
            0 => B::GetText { selector, frame },
            offset => B::TextFrom { selector, offset, frame },
        },
        "eval" => B::Eval { script: need(raw(a, "script"), action, "script")?, frame },
        "back" => B::Back,
        "forward" => B::Forward,
        "reload" => B::Reload,
        "tabs" => B::Tabs,
        "new_tab" => B::NewTab { url: word(a, "url") },
        "switch_tab" => B::SwitchTab { tab: need(word(a, "tab"), action, "tab, as tabs lists it (t2)")? },
        "close_tab" => B::CloseTab { tab: word(a, "tab") },
        "console" => B::Console { query: word(a, "query") },
        "network" => B::Network { query: word(a, "query") },
        o => return Err(format!("unknown browser action {o:?}; there is {}", BROWSER_ACTIONS.join(", "))),
    })
}

/// Runs a call of the browser tool. `vault` is whether the agent may use credentials.
pub async fn browser(st: &AppState, vm: &vmops::Vm, args: &Value, vault: bool) -> Result<VmOutput, String> {
    let action = browser_action(args)?;
    let newer_one = action.is_gui_tools();
    if newer_one {
        require_feature(st, vm, FEATURE_GUI_TOOLS, &newer(args)).await.map_err(|e| e + OLD_BROWSER)?;
    } else if word(args, "frame").is_some() {
        require_feature(st, vm, FEATURE_FRAMES_DESKTOP_FILL, "support for frames").await?;
    }
    let mut out = call(st, vm, VmRequest::Browser { action }, Duration::from_secs(150)).await.map_err(|e| {
        match newer_one && e.contains(OLD_IMAGE) {
            true => e + OLD_BROWSER,
            false => e,
        }
    })?;
    if let Some(note) = out.data.as_ref().and_then(|d| super::vault::passkey_note(d, vault)) {
        out.text.push_str(&format!("\n{note}"));
    }
    Ok(out)
}

// --- The desktop

pub fn desktop_action(a: &Value) -> Result<DesktopAction, String> {
    use DesktopAction as D;
    let action = a["action"].as_str().unwrap_or("").trim();
    let int = |k: &str| need(number(a, k).map(|n| n.round() as i32), action, k);
    let maybe = |k: &str| number(a, k).map(|n| n.round() as i32);
    let modifiers = word(a, "modifiers");
    let with = |button: Option<&str>, count: u32| -> Result<D, String> {
        let (x, y) = (int("x")?, int("y")?);
        let button = button.map(String::from);
        Ok(match (&modifiers, count) {
            (None, 1 | 2) => D::Click { x, y, button, double: count == 2 },
            _ => D::ClickWith { x: Some(x), y: Some(y), button, count, modifiers: modifiers.clone() },
        })
    };
    Ok(match action {
        "screenshot" => D::Screenshot,
        // Where the pointer is, without a place.
        "click" if maybe("x").is_none() && maybe("y").is_none() => {
            D::ClickWith { x: None, y: None, button: None, count: 1, modifiers }
        }
        "click" => with(None, 1)?,
        "double_click" => with(None, 2)?,
        "triple_click" => with(None, 3)?,
        "right_click" => with(Some("right"), 1)?,
        "middle_click" => with(Some("middle"), 1)?,
        "mouse_move" => D::MouseMove { x: int("x")?, y: int("y")? },
        "drag" => D::Drag { from_x: int("x")?, from_y: int("y")?, to_x: int("to_x")?, to_y: int("to_y")? },
        "mouse_down" => D::MouseButton { down: true, x: maybe("x"), y: maybe("y") },
        "mouse_up" => D::MouseButton { down: false, x: maybe("x"), y: maybe("y") },
        "type" => D::Type { text: need(raw(a, "text"), action, "text")? },
        "key" => D::Key { keys: need(word(a, "keys").or_else(|| word(a, "key")), action, "keys, e.g. Return")? },
        "hold_key" => D::HoldKey {
            keys: need(word(a, "keys").or_else(|| word(a, "key")), action, "keys")?,
            ms: millis(a, MAX_HOLD).unwrap_or(1000),
        },
        "scroll" => D::Scroll {
            x: int("x")?,
            y: int("y")?,
            direction: word(a, "direction").unwrap_or_else(|| "down".into()),
            amount: number(a, "amount").map(|v| v.max(0.0) as u32),
        },
        "zoom" => D::Zoom { x: int("x")?, y: int("y")?, to_x: int("to_x")?, to_y: int("to_y")? },
        "elements" => D::Elements { query: word(a, "query") },
        "windows" => D::Windows,
        "focus_window" => D::FocusWindow { window: need(word(a, "window"), action, "window")? },
        // The computer has no such action: the control plane waits, then looks.
        "wait" => D::Screenshot,
        o => return Err(format!("unknown computer action {o:?}; there is {}", COMPUTER_ACTIONS.join(", "))),
    })
}

/// Runs a call of the computer tool.
pub async fn computer(st: &AppState, vm: &vmops::Vm, args: &Value) -> Result<VmOutput, String> {
    let action = desktop_action(args)?;
    if action.is_gui_tools() {
        require_feature(st, vm, FEATURE_GUI_TOOLS, &newer(args)).await?;
    }
    if args["action"] == "wait" {
        tokio::time::sleep(Duration::from_millis(millis(args, MAX_WAIT).unwrap_or(1000))).await;
    }
    call(st, vm, VmRequest::Desktop { action }, Duration::from_secs(60)).await
}

/// What a computer from before `FEATURE_GUI_TOOLS` lacks, for the error that says so.
fn newer(args: &Value) -> String {
    format!("the action {} as you asked for it", args["action"].as_str().unwrap_or("?"))
}

const OLD_IMAGE: &str = "runs an older image that cannot do this";
/// What a computer without snapshots and refs can do, for the agent to go on with.
const OLD_BROWSER: &str = ". Until then this browser takes only navigate, click, type, press, screenshot, get_text, eval and back, with CSS selectors (no refs)";

/// Sends a request that a computer with an older image may not know.
pub async fn call(st: &AppState, vm: &vmops::Vm, req: VmRequest, timeout: Duration) -> Result<VmOutput, String> {
    vmops::call(st, vm, req, timeout).await.map_err(|e| {
        if e.contains("HTTP 422") {
            format!("computer {} {OLD_IMAGE}; recreate it from a current image", vm.name)
        } else {
            e
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(v: Value) -> Value {
        serde_json::to_value(browser_action(&v).unwrap()).unwrap()
    }

    fn d(v: Value) -> Value {
        serde_json::to_value(desktop_action(&v).unwrap()).unwrap()
    }

    #[test]
    fn plain_actions_reach_older_computers_as_before() {
        assert_eq!(
            b(json!({ "action": "click", "selector": "e12", "button": "left", "count": 1 })),
            json!({ "action": "click", "selector": "e12" })
        );
        assert_eq!(
            b(json!({ "action": "type", "selector": "#q", "text": "", "frame": "#f" })),
            json!({ "action": "type", "selector": "#q", "text": "", "frame": "#f" })
        );
        assert_eq!(b(json!({ "action": "screenshot", "labels": false })), json!({ "action": "screenshot" }));
        assert_eq!(b(json!({ "action": "get_text", "offset": 0 }))["action"], "get_text");
        assert_eq!(
            d(json!({ "action": "double_click", "x": "10", "y": 20.4 })),
            json!({ "action": "click", "x": 10, "y": 20, "button": null, "double": true })
        );
        for a in ["navigate", "press", "eval", "back"] {
            let action = browser_action(&json!({ "action": a, "url": "u", "key": "k", "script": "s" })).unwrap();
            assert!(!action.is_gui_tools(), "{a}");
        }
    }

    #[test]
    fn extras_make_the_newer_actions() {
        let v = b(json!({ "action": "click", "x": 5, "y": 6.5, "count": 2, "modifiers": "Control" }));
        assert_eq!((&v["action"], &v["x"], &v["count"]), (&json!("click_with"), &json!(5.0), &json!(2)));
        let v = b(json!({ "action": "type", "ref": "e3", "text": 2026, "submit": true }));
        assert_eq!((&v["selector"], &v["text"], &v["submit"]), (&json!("e3"), &json!("2026"), &json!(true)));
        assert_eq!(b(json!({ "action": "type", "text": "x" }))["selector"], "");
        assert_eq!(b(json!({ "action": "type", "selector": "e3", "clear": true }))["text"], "");
        assert_eq!(b(json!({ "action": "get_text", "offset": 15000 }))["action"], "text_from");
        assert_eq!(b(json!({ "action": "wait", "text": "Done", "seconds": 600 }))["ms"], 60_000);
        assert_eq!(b(json!({ "action": "select", "selector": "e1", "values": "Korea" }))["values"], json!(["Korea"]));
        let v = b(json!({ "action": "drag", "selector": "e1", "to_x": 3, "to_y": 4 }));
        assert_eq!(v["to"], json!({ "x": 3.0, "y": 4.0 }));
        assert_eq!(d(json!({ "action": "triple_click", "x": 1, "y": 2 }))["count"], 3);
        assert_eq!(d(json!({ "action": "click", "x": 1, "y": 2, "modifiers": "ctrl" }))["modifiers"], "ctrl");
        assert_eq!(d(json!({ "action": "hold_key", "keys": "w", "seconds": 1.5 }))["ms"], 1500);
    }

    #[test]
    fn calls_on_one_screen_run_in_order_and_the_rest_side_by_side() {
        let (a, b) = (Some(Uuid::from_u128(1)), Some(Uuid::from_u128(2)));
        let got = chains(vec![(a, "click"), (None, "bash"), (b, "shot"), (a, "type"), (None, "grep"), (a, "press")]);
        let want = vec![
            vec![(0, "click"), (3, "type"), (5, "press")],
            vec![(1, "bash")],
            vec![(2, "shot")],
            vec![(4, "grep")],
        ];
        assert_eq!(got, want);
        assert!(on_screen("credentials", &json!({ "action": "fill" })));
        assert!(!on_screen("credentials", &json!({ "action": "list" })) && !on_screen("bash", &json!({})));
    }

    #[test]
    fn what_is_missing_is_named() {
        let e = |v: Value| browser_action(&v).unwrap_err();
        assert!(e(json!({ "action": "click" })).contains("x and y"));
        assert!(e(json!({ "action": "upload", "selector": "e1" })).contains("paths"));
        assert!(e(json!({ "action": "dialog" })).contains("accept"));
        assert!(e(json!({ "action": "scroll" })).contains("direction"));
        // The vault's actions are not the model's.
        for a in ["fill", "passkey_request", "passkey_respond", ""] {
            assert!(e(json!({ "action": a, "selector": "e1", "text": "x" })).contains("unknown browser action"));
        }
        let e = |v: Value| desktop_action(&v).unwrap_err();
        assert!(e(json!({ "action": "drag", "x": 1, "y": 2, "to_x": 3 })).contains("to_y"));
        assert!(e(json!({ "action": "fill", "x": 1, "y": 2, "text": "x" })).contains("unknown computer action"));
    }

    /// Every action and argument the specs offer is one the mapping knows.
    #[test]
    fn the_specs_match_the_actions() {
        let all = json!({ "url": "u", "selector": "e1", "text": "t", "key": "k", "keys": "k", "values": ["v"], "x": 1, "y": 1,
            "to_x": 2, "to_y": 2, "direction": "down", "paths": ["p"], "accept": true, "script": "s", "tab": "t1", "window": "w" });
        for a in BROWSER_ACTIONS {
            let mut v = all.clone();
            v["action"] = json!(a);
            assert!(browser_action(&v).is_ok_and(|a| a.for_model()), "{a}");
        }
        for a in COMPUTER_ACTIONS {
            let mut v = all.clone();
            v["action"] = json!(a);
            assert!(desktop_action(&v).is_ok(), "{a}");
        }
    }
}
