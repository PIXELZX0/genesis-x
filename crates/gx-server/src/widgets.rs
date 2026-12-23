//! Custom widgets: a small layout an agent makes for one person, with the data it shows.
//!
//! WidgetKit runs no code of ours on the Home Screen, so a widget is not a page but a
//! description: stacks of text, icons, gauges, bars and charts, with `{{bindings}}` to
//! its data. The panel, the app and the widget extension draw the same description
//! (`web/src/components/widget/`, `ios/Shared/Widgets/`), and this module checks it
//! before it is stored, so a widget that saved also draws everywhere. Layouts may also use
//! ready-made components, which `widget_components.rs` turns into plain nodes first.
//!
//! Its data changes in two ways: the agent sets it (`widget` with `set_data`, also from
//! a schedule of its own), or the widget has a refresh command that the server runs on
//! one of the agent's computers every few minutes, whose JSON output becomes the data.
//! A refresh calls no model.
use crate::{
    state::AppState,
    vmops,
    widget_components::{self, Library},
};
use gx_proto::vm::VmRequest;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

/// Widgets one person may have in an organization.
pub const MAX_PER_USER: i64 = 30;
/// Size limits, in bytes of JSON.
pub const MAX_LAYOUT: usize = 32_000;
pub const MAX_DATA: usize = 64_000;
pub const MAX_NODES: usize = 200;
pub const MAX_DEPTH: usize = 12;
/// How often a refresh command may run, in minutes.
pub const MIN_REFRESH: i32 = 1;
pub const MAX_REFRESH: i32 = 24 * 60;
const REFRESH_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_COMMAND: usize = 4_000;

/// Sizes a widget can come in: the Home Screen's (and Mac desktop's), then the Lock
/// Screen's.
pub const FAMILIES: &[&str] = &["small", "medium", "large", "extra_large", "circular", "rectangular", "inline"];

/// The icons a layout may use, by our own names. Each client maps them to its own set
/// (SF Symbols on Apple platforms, lucide in the panel).
#[rustfmt::skip]
pub const ICONS: &[&str] = &[
    "sun", "moon", "cloud", "cloud_sun", "rain", "snow", "storm", "wind", "thermometer", "drop", "umbrella",
    "calendar", "clock", "timer", "alarm", "bell", "check", "check_circle", "x_circle", "alert", "info", "star",
    "heart", "flag", "bookmark", "trend_up", "trend_down", "arrow_up", "arrow_down", "arrow_right", "chart",
    "bars", "dollar", "bitcoin", "cart", "card", "mail", "message", "phone", "user", "users", "home",
    "building", "map", "pin", "car", "plane", "train", "bike", "walk", "server", "cpu", "terminal", "code",
    "git", "globe", "wifi", "battery", "bolt", "lock", "key", "shield", "music", "play", "pause", "book",
    "news", "coffee", "food", "dumbbell", "flame", "leaf", "gift", "sparkles", "list", "checklist",
    "package", "bot", "inbox", "pencil", "camera", "image", "film", "gamepad", "trophy", "graduation",
    "briefcase", "zap", "rocket", "target",
];

pub const NODE_TYPES: &[&str] =
    &["vstack", "hstack", "zstack", "text", "icon", "gauge", "progress", "chart", "list", "date", "spacer", "divider"];
const COLORS: &[&str] = &[
    "primary",
    "secondary",
    "tertiary",
    "accent",
    "green",
    "red",
    "orange",
    "yellow",
    "blue",
    "purple",
    "pink",
    "teal",
];
const TEXT_STYLES: &[&str] = &["caption", "footnote", "body", "headline", "title", "large", "number"];
const WEIGHTS: &[&str] = &["regular", "medium", "semibold", "bold"];
const ALIGNS: &[&str] = &["start", "center", "end"];
const DATE_FORMATS: &[&str] = &["relative", "timer", "time", "date", "datetime"];

/// Keys every node may have.
pub const COMMON: &[&str] = &["type", "if", "padding", "grow", "background", "radius"];

fn keys_for(ty: &str) -> &'static [&'static str] {
    match ty {
        "vstack" | "hstack" | "zstack" => &["children", "spacing", "align"],
        "text" => &["text", "style", "weight", "color", "mono", "lines", "align", "size"],
        "icon" => &["name", "size", "color"],
        "gauge" => &["value", "min", "max", "label", "color", "size"],
        "progress" => &["value", "min", "max", "color"],
        "chart" => &["values", "kind", "color", "height"],
        "list" => &["items", "item", "max", "spacing"],
        "date" => &["at", "format", "style", "weight", "color", "mono", "align", "size"],
        "spacer" => &["size"],
        "divider" => &["color"],
        _ => &[],
    }
}

/// The format, as the `widget` tool's `guide` gives it to agents. The "Widgets"
/// section of docs/agents.md says the same for people.
pub const GUIDE: &str = r##"# Widget layout

A widget is JSON, not code: the Home Screen runs none. Write a layout and the data it shows; the panel, the app and the widget on the person's iPhone, iPad or Mac draw it the same way.

## Top level
{
  "families": ["small", "medium"],      // sizes it supports (default small, medium, large). Also extra_large (iPad, Mac) and the Lock Screen's circular, rectangular, inline
  "background": "#0e1116",              // a colour, or {"gradient": ["#1d2b64", "#f8cdda"]} (top to bottom). Default: the system's widget background
  "tint": "#7aa2ff",                    // the colour "accent" means
  "link": "https://example.com",        // opened when the widget is tapped (default: the widget in the Genesis X app)
  "body": { ...node... },               // the layout for every size
  "small": { ...node... }               // optional: a layout for one size, used instead of body there (any family name)
}
Sizes in points: small 158×158, medium 338×158, large 338×354, extra_large 715×354, circular 76×76, rectangular 172×76, inline is one line of text and one icon. The system adds about 16 points of margin on the Home Screen, so a small widget has about 126×126 points inside it: leave slack, because text is taller and wider on some devices (a `number` line is about 57 points tall). Lock Screen sizes are drawn in one colour by the system.

## Nodes
Every node has "type" and may have: "if": "{{path}}" (shown only when the value is true, a non-empty string, list or a number other than 0), "padding": 0–32, "grow": true (takes the space left in its stack), "background": colour (a filled box behind it) with "radius": 0–24.

- vstack / hstack / zstack: "children": [nodes], "spacing": 0–40 (default 8), "align": start | center | end (default start in a vstack, center in an hstack and a zstack)
- text: "text": "Seoul {{temp}}°", "style": caption | footnote | body (default) | headline | title | large | number, "size": 8–64 points instead of a style, "weight": regular | medium | semibold | bold, "color", "mono": true, "lines": 1–10, "align": start | center | end
- icon: "name" (see Icons), "size": 8–80 (default 16), "color"
- gauge: a ring. "value", with "min" (0) and "max" (1), "label": text in the middle, "color", "size": 24–160 (default 56)
- progress: a bar. "value", "min", "max", "color"
- chart: "values": [numbers] or "{{path}}", "kind": line | bar, "color", "height": 16–200 (default 40)
- list: repeats "item" (a node) for each element of "items" ("{{path}}" to a list in the data), at most "max" (1–20, default 5), with "spacing". Inside it "{{item}}" is the element, "{{item.title}}" a field of it, "{{index}}" its position from 1
- date: "at": an ISO 8601 time, "format": relative ("in 2 hours", the default) | timer (counts down or up every second, without a refresh) | time | date | datetime, plus the text keys
- spacer: empty space that grows; "size" makes it fixed
- divider: a thin line, "color"

Sizing: the top node fills the widget (one that is not a stack, such as a gauge, is centred in it). A stack is as big as its content, except that a spacer or a child with "grow" makes it take all the room along its direction (a vstack with a spacer is as tall as it can be, an hstack with one as wide). Progress bars, charts, dividers and lists take the whole width. Text that does not fit is cut off with "…": keep words short, and test the small size.

Colours: primary, secondary, tertiary (text greys), accent, green, red, orange, yellow, blue, purple, pink, teal, or "#rrggbb" / "#rrggbbaa". Any colour may be a binding.

## Data and bindings
"{{temp}}", "{{city.name}}", "{{days.0.high}}" are replaced by values from the widget's data, a JSON object. A string that is only one binding keeps its value's type, so "value": "{{ratio}}" gives a gauge a number and "values": "{{history}}" a chart a list. A missing value is an empty string. Format numbers in the data the way they should read ("12.4k", "68%"): the layout does not calculate.

## Refreshing
- set_data replaces the data (merge: true changes only the keys you give). Use it when you have the values now, and from a schedule of yours for regular updates that need you.
- refresh.command runs on one of your computers every refresh.every_minutes (1 to 1440) without you: a shell command whose standard output is the new data, one JSON object (for example `curl -s https://... | jq '{temp: .current.temp_c, ...}'`). It gets 60 seconds. Stderr and a non-zero exit keep the old data and show the error. Test it with action refresh before you rely on it. Commands cannot use vault secrets.

## Icons
"##;

pub fn guide(lib: &Library) -> String {
    format!("{GUIDE}{}\n\n{COMPONENTS_GUIDE}{}", ICONS.join(", "), lib.summary())
}

/// The rest of the guide: components, followed by the list of them.
const COMPONENTS_GUIDE: &str = r##"# Components
Ready-made parts that look right at widget sizes. Build a widget from them first, and write nodes by hand only for what none of them shows. Put one anywhere a node goes:
{ "type": "component", "name": "metric", "props": { "label": "CPU", "value": "{{cpu}}%" } }
It may also have if, padding, grow, background and radius, as any node. Prop values may hold bindings to the widget's data (except a choice), "node" and "nodes" props take nodes or other components, and in the props of rows and agenda "{{item.x}}" is a field of the list's element. A whole widget:
{ "families": ["medium"], "tint": "#7aa2ff", "body": { "type": "vstack", "children": [
  { "type": "component", "name": "header", "props": { "title": "Server", "icon": "server", "trailing": "{{uptime}}" } },
  { "type": "component", "name": "progress_row", "props": { "label": "CPU", "value": "{{cpu}}", "text": "{{cpu_text}}" } },
  { "type": "component", "name": "progress_row", "props": { "label": "Memory", "value": "{{mem}}", "text": "{{mem_text}}", "color": "purple" } }
] } }
get gives a widget's layout with its components, as you wrote it, to edit and send back.

## Making a component
When the person asks for one, or when you would write the same nodes in a second widget, make a component with create_component (name, description, component). Every agent working for this person can then use it. component is:
{
  "props": { "label": { "type": "text", "required": true, "description": "above the value" },
             "color": { "type": "color", "default": "accent" } },
  "body": { ...node, which may use other components... },
  "example": { "props": { "label": "Rain", ... }, "data": { ...only if the example's props bind to data... }, "family": "small" }
}
- Prop types: text, number, boolean, color, icon, list, date, choice (with "options": ["a", "b"]), node, nodes. A prop is required, has a default, or is left out when not given.
- The body reads props as "{{props.label}}"; alone in a string it keeps the value's type. It cannot read the widget's data: what it shows comes through its props. Inside a list of its own it may read {{item}}, and a prop may default to "{{item.title}}".
- An optional prop needs no if: a text, icon, gauge, progress, chart, list or date whose content is a prop that was not given is left out, and so is any other key set to it. Use "if": "{{props.x}}" to leave out more, such as a whole line.
- A nodes prop goes in as "children": "{{props.children}}", or as one element among other children.
- style, weight, align, format, kind, min and max do not take bindings when a widget draws: make such a prop a choice, or a number that is always given as one.
- Name it for what it shows, in lowercase (sensor_tile), not for one widget. components with a name shows one in full, the built-in ones too, as examples.
- update_component changes every widget that uses it at once, and is refused if one would no longer draw. delete_component leaves widgets that use it as they look.

## Components there are
"*" marks the props a component needs.
"##;

/// What a layout check found besides errors: bindings with nothing in the data.
#[derive(Default, Debug)]
pub struct Check {
    pub missing: Vec<String>,
}

/// Check a layout against the format, and its bindings against `data`.
pub fn check(layout: &Value, data: &Value) -> Result<Check, String> {
    let size = serde_json::to_string(layout).map(|s| s.len()).unwrap_or(usize::MAX);
    if size > MAX_LAYOUT {
        return Err(format!("the layout is {size} bytes; keep it under {MAX_LAYOUT}"));
    }
    let top = layout.as_object().ok_or("the layout must be a JSON object with a body")?;
    for k in top.keys() {
        if !["families", "background", "tint", "link", "body"].contains(&k.as_str()) && !FAMILIES.contains(&k.as_str())
        {
            return Err(format!(
                "unknown key {k:?} in the layout: use families, background, tint, link, body or a family name"
            ));
        }
    }
    if let Some(f) = top.get("families") {
        let list = f.as_array().filter(|a| !a.is_empty()).ok_or("families must be a list of sizes")?;
        for v in list {
            let name = v.as_str().unwrap_or_default();
            if !FAMILIES.contains(&name) {
                return Err(format!("unknown family {v}: use {}", FAMILIES.join(", ")));
            }
        }
    }
    if let Some(bg) = top.get("background") {
        match bg {
            Value::String(s) => color(s, "background")?,
            Value::Object(o) => {
                let g = o
                    .get("gradient")
                    .and_then(Value::as_array)
                    .filter(|g| (2..=4).contains(&g.len()) && o.len() == 1)
                    .ok_or("background is a colour or {\"gradient\": [2 to 4 colours]}")?;
                for c in g {
                    color(c.as_str().unwrap_or_default(), "gradient")?;
                }
            }
            _ => return Err("background is a colour or {\"gradient\": [colours]}".into()),
        }
    }
    if let Some(t) = top.get("tint") {
        color(t.as_str().unwrap_or_default(), "tint")?;
    }
    if let Some(l) = top.get("link") {
        let l = l.as_str().unwrap_or_default();
        if !(l.starts_with("https://") || l.starts_with("http://") || l.starts_with("genesisx://")) || l.len() > 2000 {
            return Err("link must be an http(s):// or genesisx:// address".into());
        }
    }
    let mut walk = Walk { nodes: 0, bindings: Vec::new() };
    let mut any = false;
    for k in std::iter::once("body").chain(FAMILIES.iter().copied()) {
        if let Some(n) = top.get(k) {
            walk.node(n, 0, false).map_err(|e| format!("{k}: {e}"))?;
            any = true;
        }
    }
    if !any {
        return Err("the layout needs a body (or a layout for each family it supports)".into());
    }
    let mut missing: Vec<String> = walk.bindings.into_iter().filter(|p| lookup(data, p).is_none()).collect();
    missing.sort();
    missing.dedup();
    Ok(Check { missing })
}

/// Check one node on its own, as if in a list.
pub fn check_node(n: &Value) -> Result<(), String> {
    Walk { nodes: 0, bindings: Vec::new() }.node(n, 0, true)
}

struct Walk {
    nodes: usize,
    bindings: Vec<String>,
}

impl Walk {
    fn node(&mut self, n: &Value, depth: usize, in_list: bool) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!("the layout has more than {MAX_NODES} nodes"));
        }
        if depth > MAX_DEPTH {
            return Err(format!("nodes nest deeper than {MAX_DEPTH} levels"));
        }
        let o = n.as_object().ok_or("each node is a JSON object with a type")?;
        let ty = o.get("type").and_then(Value::as_str).ok_or("a node has no type")?;
        if !NODE_TYPES.contains(&ty) {
            return Err(format!("unknown node type {ty:?}: use {}", NODE_TYPES.join(", ")));
        }
        let allowed = keys_for(ty);
        for k in o.keys() {
            if !COMMON.contains(&k.as_str()) && !allowed.contains(&k.as_str()) {
                return Err(format!("{ty} has no key {k:?}; it takes {}", allowed.join(", ")));
            }
        }
        // Strings: bindings and enumerations.
        for (k, v) in o {
            if let Value::String(s) = v {
                for p in bindings(s) {
                    if !(in_list && (p == "item" || p == "index" || p.starts_with("item."))) {
                        self.bindings.push(p);
                    }
                }
            }
            let is_binding = v.as_str().is_some_and(|s| whole_binding(s).is_some());
            let one_of = |list: &[&str]| -> Result<(), String> {
                match v.as_str() {
                    Some(s) if list.contains(&s) || is_binding => Ok(()),
                    _ => Err(format!("{ty}.{k} is one of {}", list.join(", "))),
                }
            };
            match k.as_str() {
                "color" | "background" => color(v.as_str().ok_or(format!("{ty}.{k} is a colour"))?, k)?,
                "style" if ty == "text" || ty == "date" => one_of(TEXT_STYLES)?,
                "weight" => one_of(WEIGHTS)?,
                "align" => one_of(ALIGNS)?,
                "format" => one_of(DATE_FORMATS)?,
                "kind" => one_of(&["line", "bar"])?,
                "name" if ty == "icon" => {
                    if !(is_binding || v.as_str().is_some_and(|s| ICONS.contains(&s))) {
                        return Err(format!("unknown icon {v}; the widget guide lists them"));
                    }
                }
                "padding" => number(v, 0.0, 32.0, ty, k)?,
                "radius" => number(v, 0.0, 24.0, ty, k)?,
                "spacing" => number(v, 0.0, 40.0, ty, k)?,
                "lines" => number(v, 1.0, 10.0, ty, k)?,
                "max" if ty == "list" => number(v, 1.0, 20.0, ty, k)?,
                "size" => match ty {
                    "text" | "date" => number(v, 8.0, 64.0, ty, k)?,
                    "icon" => number(v, 8.0, 80.0, ty, k)?,
                    "gauge" => number(v, 24.0, 160.0, ty, k)?,
                    _ => number(v, 0.0, 400.0, ty, k)?,
                },
                "height" => number(v, 16.0, 200.0, ty, k)?,
                "grow" | "mono" if !v.is_boolean() => return Err(format!("{ty}.{k} is true or false")),
                "if" if !is_binding => return Err(format!("{ty}.if is one binding, such as \"{{{{has_alerts}}}}\"")),
                "values"
                    if !(is_binding
                        || v.as_array().is_some_and(|a| a.len() <= 200 && a.iter().all(Value::is_number))) =>
                {
                    return Err("chart.values is a list of up to 200 numbers or one binding".into())
                }
                "items" if !is_binding => {
                    return Err("list.items is one binding to a list in the data, such as \"{{items}}\"".into())
                }
                "value" | "min" | "max" if ty != "list" && !(v.is_number() || is_binding) => {
                    return Err(format!("{ty}.{k} is a number or one binding"))
                }
                _ => {}
            }
        }
        match ty {
            "vstack" | "hstack" | "zstack" => {
                let kids = o
                    .get("children")
                    .and_then(Value::as_array)
                    .ok_or(format!("{ty} needs children: a list of nodes"))?;
                if kids.len() > 30 {
                    return Err(format!("{ty} has more than 30 children"));
                }
                for c in kids {
                    self.node(c, depth + 1, in_list)?;
                }
            }
            "text" if !o.get("text").is_some_and(Value::is_string) => return Err("text needs text: a string".into()),
            "icon" if o.get("name").is_none() => return Err("icon needs a name".into()),
            "gauge" | "progress" if o.get("value").is_none() => return Err(format!("{ty} needs a value")),
            "chart" if o.get("values").is_none() => return Err("chart needs values".into()),
            "date" if !o.get("at").is_some_and(Value::is_string) => {
                return Err("date needs at: an ISO 8601 time".into())
            }
            "list" => {
                o.get("items").ok_or("list needs items: a binding to a list, such as \"{{items}}\"")?;
                let item = o.get("item").ok_or("list needs item: the node to repeat")?;
                self.node(item, depth + 1, true)?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn number(v: &Value, lo: f64, hi: f64, ty: &str, k: &str) -> Result<(), String> {
    match v.as_f64() {
        Some(n) if (lo..=hi).contains(&n) => Ok(()),
        _ => Err(format!("{ty}.{k} is a number from {lo} to {hi}")),
    }
}

pub fn color(s: &str, what: &str) -> Result<(), String> {
    if COLORS.contains(&s) || whole_binding(s).is_some() {
        return Ok(());
    }
    let hex = s.strip_prefix('#').unwrap_or_default();
    if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(());
    }
    Err(format!("{what}: {s:?} is not a colour; use {} or #rrggbb", COLORS.join(", ")))
}

pub fn binding_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\{\{\s*([A-Za-z0-9_.\-]+)\s*\}\}").expect("valid"))
}

/// The paths a string binds to.
pub fn bindings(s: &str) -> Vec<String> {
    binding_re().captures_iter(s).map(|c| c[1].to_string()).collect()
}

/// The path of a string that is nothing but one binding.
pub fn whole_binding(s: &str) -> Option<&str> {
    let c = binding_re().captures(s.trim())?;
    (c.get(0)?.as_str().len() == s.trim().len()).then(|| c.get(1).map(|m| m.as_str())).flatten()
}

/// `a.b.0.c` in a JSON value.
pub fn lookup<'a>(data: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(data, |v, part| match v {
        Value::Object(o) => o.get(part),
        Value::Array(a) => part.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => None,
    })
}

/// Check new data: a JSON object within the size limit.
pub fn check_data(data: &Value) -> Result<(), String> {
    if !data.is_object() {
        return Err("data must be a JSON object, such as {\"temp\": \"21°\"}".into());
    }
    let size = serde_json::to_string(data).map(|s| s.len()).unwrap_or(usize::MAX);
    if size > MAX_DATA {
        return Err(format!("the data is {size} bytes; keep it under {MAX_DATA}"));
    }
    Ok(())
}

pub fn check_command(cmd: &str) -> Result<(), String> {
    if cmd.trim().is_empty() {
        return Err("refresh.command is empty".into());
    }
    if cmd.len() > MAX_COMMAND {
        return Err(format!("refresh.command is limited to {MAX_COMMAND} bytes; put a longer script in a file on the computer and run that"));
    }
    Ok(())
}

pub fn check_minutes(m: i64) -> Result<i32, String> {
    if (MIN_REFRESH as i64..=MAX_REFRESH as i64).contains(&m) {
        Ok(m as i32)
    } else {
        Err(format!("refresh.every_minutes is from {MIN_REFRESH} to {MAX_REFRESH}"))
    }
}

/// The JSON a refresh command printed: its standard output, without the stderr part
/// gx-vm appends.
fn parse_output(text: &str) -> Result<Value, String> {
    let out = match text.find("[stderr]\n") {
        Some(0) => "",
        Some(i) if text[..i].ends_with('\n') => &text[..i],
        _ => text,
    };
    let out = out.trim();
    if out.is_empty() || out == "(no output)" {
        return Err("the command printed nothing; it should print one JSON object".into());
    }
    let v: Value = serde_json::from_str(out).map_err(|e| {
        let head: String = out.chars().take(200).collect();
        format!("the command's output is not JSON ({e}): {head}")
    })?;
    check_data(&v)?;
    Ok(v)
}

/// Run a widget's refresh command now, store what it printed (or the error), and set the
/// next run. Returns the new data or the error.
pub async fn refresh(st: &AppState, id: Uuid) -> Result<Value, String> {
    type Row = (Option<String>, Option<Uuid>, Option<Uuid>, Option<i32>);
    let row: Option<Row> =
        sqlx::query_as("SELECT refresh_command, refresh_vm_id, agent_id, refresh_minutes FROM widgets WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await
            .map_err(|e| e.to_string())?;
    let (cmd, vm, agent, minutes) = row.ok_or("the widget was deleted")?;
    let cmd = cmd.ok_or("this widget has no refresh command; its agent sets its data")?;
    let result = run_command(st, &cmd, vm, agent).await;
    let next = minutes.map(|m| chrono::Utc::now() + chrono::Duration::minutes(m as i64));
    let stored = match &result {
        Ok(data) => {
            sqlx::query(
                "UPDATE widgets SET data = $2, data_updated_at = now(), last_error = NULL,
                        next_refresh_at = COALESCE($3, next_refresh_at) WHERE id = $1",
            )
            .bind(id)
            .bind(crate::runtime::pg_json(data).unwrap_or_default())
            .bind(next)
            .execute(&st.db)
            .await
        }
        Err(e) => {
            sqlx::query(
                "UPDATE widgets SET last_error = $2, next_refresh_at = COALESCE($3, next_refresh_at) WHERE id = $1",
            )
            .bind(id)
            .bind(crate::runtime::pg_text(e).chars().take(2000).collect::<String>())
            .bind(next)
            .execute(&st.db)
            .await
        }
    };
    stored.map_err(|e| e.to_string())?;
    result
}

async fn run_command(st: &AppState, cmd: &str, vm: Option<Uuid>, agent: Option<Uuid>) -> Result<Value, String> {
    let agent = agent.ok_or("the agent that made this widget was deleted")?;
    let vm = vm.ok_or("the computer this widget refreshes on was deleted")?;
    // Still the agent's computer, and the agent still runs commands.
    let ok: Option<(bool,)> = sqlx::query_as(
        "SELECT 'shell' = ANY(a.tools) FROM agent_vms av JOIN agents a ON a.id = av.agent_id
         WHERE av.agent_id = $1 AND av.vm_id = $2",
    )
    .bind(agent)
    .bind(vm)
    .fetch_optional(&st.db)
    .await
    .map_err(|e| e.to_string())?;
    match ok {
        None => return Err("the computer this widget refreshes on is no longer attached to its agent".into()),
        Some((false,)) => return Err("the agent no longer has its shell tools, which run the refresh command".into()),
        Some((true,)) => {}
    }
    let vm = vmops::get(st, vm).await.map_err(|e| e.to_string())?;
    let req = VmRequest::Exec {
        command: cmd.to_string(),
        cwd: None,
        timeout_ms: Some(REFRESH_TIMEOUT.as_millis() as u64),
        env: Default::default(),
    };
    let out = vmops::call(st, &vm, req, REFRESH_TIMEOUT + Duration::from_secs(15)).await?;
    if out.is_error {
        let tail: String = out.text.chars().rev().take(1500).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(format!("the command failed: {tail}"));
    }
    parse_output(&out.text)
}

/// Widgets whose refresh command is running now. A command may take longer than the
/// shortest interval (a minute), and the next run then waits for the next turn.
static RUNNING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<Uuid>>> =
    std::sync::LazyLock::new(Default::default);

/// Marks a widget's refresh as running until dropped; None when it already runs.
struct Running(Uuid);

impl Running {
    fn start(id: Uuid) -> Option<Running> {
        // The lock is let go before a Running exists: one dropped under it would deadlock.
        let fresh = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
        fresh.then(|| Running(id))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Start the refreshes that are due. Each is claimed by moving its next run forward
/// first, so a slow command is not started twice; one still running is skipped.
pub async fn run_due(st: &AppState) -> anyhow::Result<()> {
    let due: Vec<(Uuid,)> = sqlx::query_as(
        "UPDATE widgets SET next_refresh_at = now() + make_interval(mins => refresh_minutes)
         WHERE id IN (SELECT id FROM widgets WHERE refresh_command IS NOT NULL AND refresh_minutes IS NOT NULL
                      AND next_refresh_at <= now() ORDER BY next_refresh_at LIMIT 20 FOR UPDATE SKIP LOCKED)
         RETURNING id",
    )
    .fetch_all(&st.db)
    .await?;
    for (id,) in due {
        let Some(running) = Running::start(id) else { continue };
        let st = st.clone();
        tokio::spawn(async move {
            let _running = running;
            if let Err(e) = refresh(&st, id).await {
                tracing::debug!(widget = %id, "widget refresh failed: {e}");
            }
        });
    }
    Ok(())
}

#[derive(sqlx::FromRow, Debug)]
pub struct Row {
    pub id: Uuid,
    pub org_id: Uuid,
    pub user_id: Uuid,
    pub agent_id: Option<Uuid>,
    pub agent_name: Option<String>,
    pub character: Option<String>,
    pub character_color: Option<String>,
    pub session_id: Option<Uuid>,
    pub name: String,
    pub description: String,
    pub layout: Value,
    /// The layout with its components, when it uses some (`widget_components.rs`).
    pub source: Option<Value>,
    pub data: Value,
    pub refresh_command: Option<String>,
    pub refresh_vm_id: Option<Uuid>,
    pub vm_name: Option<String>,
    pub refresh_minutes: Option<i32>,
    pub next_refresh_at: Option<chrono::DateTime<chrono::Utc>>,
    pub data_updated_at: chrono::DateTime<chrono::Utc>,
    pub last_error: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Select [`Row`]s; add WHERE and ORDER BY.
pub fn select() -> String {
    "SELECT w.id, w.org_id, w.user_id, w.agent_id, a.name AS agent_name, a.character, a.character_color, w.session_id,
            w.name, w.description, w.layout, w.source, w.data, w.refresh_command, w.refresh_vm_id, v.name AS vm_name,
            w.refresh_minutes, w.next_refresh_at, w.data_updated_at, w.last_error, w.created_at, w.updated_at
     FROM widgets w LEFT JOIN agents a ON a.id = w.agent_id LEFT JOIN vms v ON v.id = w.refresh_vm_id"
        .to_string()
}

impl Row {
    pub fn json(&self) -> Value {
        json!({
            "id": self.id, "org_id": self.org_id, "name": self.name, "description": self.description,
            "layout": self.layout, "data": self.data,
            // Clients draw `layout`; these say how it was written.
            "source": self.source, "components": self.source.as_ref().map(widget_components::uses).unwrap_or_default(),
            "agent": self.agent_id.map(|id| json!({ "id": id, "name": self.agent_name, "character": self.character,
                                                    "character_color": self.character_color })),
            "session_id": self.session_id,
            "refresh": self.refresh_command.as_ref().map(|c| json!({
                "command": c, "every_minutes": self.refresh_minutes, "next_at": self.next_refresh_at,
                "computer": self.refresh_vm_id.map(|id| json!({ "id": id, "name": self.vm_name })),
            })),
            "data_updated_at": self.data_updated_at, "last_error": self.last_error,
            "created_at": self.created_at, "updated_at": self.updated_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weather() -> Value {
        json!({
            "families": ["small", "medium"],
            "background": { "gradient": ["#1d2b64", "#0e1116"] },
            "tint": "#7aa2ff",
            "body": { "type": "vstack", "align": "start", "spacing": 4, "children": [
                { "type": "hstack", "children": [
                    { "type": "icon", "name": "{{icon}}", "color": "yellow" },
                    { "type": "text", "text": "{{city}}", "style": "headline" }
                ]},
                { "type": "text", "text": "{{temp}}°", "style": "large", "weight": "bold" },
                { "type": "spacer" },
                { "type": "chart", "values": "{{hourly}}", "kind": "line", "color": "accent" },
                { "type": "list", "items": "{{alerts}}", "max": 2, "item": { "type": "text", "text": "{{index}}. {{item.title}}", "style": "caption" } },
                { "type": "date", "at": "{{updated}}", "format": "relative", "style": "caption", "color": "secondary", "if": "{{updated}}" }
            ]}
        })
    }

    #[test]
    fn refreshes_run_every_minute_at_most_and_never_twice_at_once() {
        assert_eq!(check_minutes(1), Ok(1));
        assert!(check_minutes(0).is_err() && check_minutes(1441).is_err());
        let id = Uuid::new_v4();
        let first = Running::start(id).expect("not running yet");
        assert!(Running::start(id).is_none());
        drop(first);
        assert!(Running::start(id).is_some());
    }

    #[test]
    fn accepts_a_full_layout_and_reports_missing_data() {
        let data = json!({ "city": "Seoul", "temp": 21, "hourly": [1, 2, 3], "alerts": [], "icon": "sun" });
        let c = check(&weather(), &data).unwrap();
        assert_eq!(c.missing, vec!["updated".to_string()]);
    }

    #[test]
    fn refuses_what_clients_cannot_draw() {
        let bad = |l: Value| check(&l, &json!({})).unwrap_err();
        assert!(bad(json!({})).contains("needs a body"));
        assert!(bad(json!({ "body": { "type": "html" } })).contains("unknown node type"));
        assert!(bad(json!({ "body": { "type": "text", "text": "a", "font": "x" } })).contains("no key \"font\""));
        assert!(bad(json!({ "body": { "type": "icon", "name": "unicorn" } })).contains("unknown icon"));
        assert!(bad(json!({ "body": { "type": "text", "text": "a", "color": "mauve" } })).contains("not a colour"));
        assert!(bad(json!({ "families": ["huge"], "body": { "type": "spacer" } })).contains("unknown family"));
        assert!(bad(json!({ "body": { "type": "list", "items": [1], "item": { "type": "spacer" } } }))
            .contains("one binding"));
        assert!(bad(json!({ "link": "javascript:alert(1)", "body": { "type": "spacer" } })).contains("link"));
        assert!(bad(json!({ "body": { "type": "text", "text": "a", "if": "yes" } })).contains("one binding"));
        let deep = (0..20).fold(json!({ "type": "spacer" }), |n, _| json!({ "type": "vstack", "children": [n] }));
        assert!(bad(json!({ "body": deep })).contains("deeper"));
    }

    #[test]
    fn bindings_and_lookup() {
        assert_eq!(bindings("{{a}} and {{ b.c }}"), vec!["a", "b.c"]);
        assert_eq!(whole_binding(" {{x.0}} "), Some("x.0"));
        assert_eq!(whole_binding("{{x}}°"), None);
        let d = json!({ "a": { "b": [ { "c": 5 } ] } });
        assert_eq!(lookup(&d, "a.b.0.c"), Some(&json!(5)));
        assert_eq!(lookup(&d, "a.x"), None);
    }

    #[test]
    fn reads_command_output() {
        assert_eq!(parse_output("{\"t\": 1}\n").unwrap(), json!({ "t": 1 }));
        assert_eq!(parse_output("{\"t\": 1}\n[stderr]\nwarning\n").unwrap(), json!({ "t": 1 }));
        assert!(parse_output("[stderr]\nboom").unwrap_err().contains("printed nothing"));
        assert!(parse_output("[1, 2]").unwrap_err().contains("JSON object"));
        assert!(parse_output("hello").unwrap_err().contains("not JSON"));
    }

    /// The samples the designs, the docs and the clients' tests use are valid, and
    /// have data for every binding.
    #[test]
    fn samples_are_valid() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/widgets/samples.json");
        let samples: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(samples.len() >= 5);
        for s in samples {
            let c = check(&s["layout"], &s["data"]).unwrap_or_else(|e| panic!("{}: {e}", s["name"]));
            assert!(c.missing.is_empty(), "{}: no data for {:?}", s["name"], c.missing);
            check_data(&s["data"]).unwrap();
        }
    }

    /// Every icon the server accepts is one the panel and the Apple apps can draw.
    #[test]
    fn clients_know_every_icon() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        for file in ["web/src/components/widget/icons.ts", "ios/Shared/Widgets/WidgetIcons.swift"] {
            let src = std::fs::read_to_string(format!("{root}/{file}")).unwrap();
            for i in ICONS {
                assert!(src.contains(&format!("{i}:")) || src.contains(&format!("\"{i}\":")), "{file} has no icon {i}");
            }
        }
    }
}
