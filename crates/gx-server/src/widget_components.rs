//! Widget components: ready-made parts of a widget layout. A layout names one and gives
//! its props (`{"type": "component", "name": "metric", "props": {…}}`) instead of writing
//! out the nodes. The server has some built in (`widget_components.json`), and agents make
//! more for the person they work for.
//!
//! Components exist only here. When a widget is saved, each is replaced by the nodes it
//! draws ([`compose`]), and the panel, the apps and the Home Screen get a layout of plain
//! nodes, as if the agent had written them. The widget also keeps the layout as written
//! (`widgets.source`), to be edited, and drawn again when one of its components changes.
//!
//! So this always holds: a widget's `layout` is its `source` drawn with the person's
//! present components. A change that would break a widget is refused, and [`lock`] keeps
//! changes to components and to layouts one after the other.
use crate::{
    runtime::pg_json,
    widgets::{self, Check, FAMILIES, ICONS, MAX_DEPTH, MAX_LAYOUT, MAX_NODES},
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::PgConnection;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};
use uuid::Uuid;

/// Components one person may have in an organization.
pub const MAX_PER_USER: i64 = 100;
const MAX_PROPS: usize = 24;
/// Size limit of a component's props, body and example, each, in bytes of JSON.
const MAX_PART: usize = 16_000;
const MAX_NAME: usize = 40;
const MAX_DESCRIPTION: usize = 300;
/// How deep components may use each other.
const MAX_NEST: usize = 6;

pub const PROP_TYPES: &[&str] =
    &["text", "number", "boolean", "color", "icon", "list", "date", "choice", "node", "nodes"];

/// Something a component takes.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    default: Option<Value>,
    /// The values a `choice` may have.
    #[serde(default)]
    options: Vec<String>,
}

/// Values that show what a component looks like.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    #[serde(default)]
    props: Map<String, Value>,
    #[serde(default)]
    data: Map<String, Value>,
    #[serde(default = "small")]
    family: String,
}

fn small() -> String {
    "small".into()
}

#[derive(Clone, Debug)]
pub struct Component {
    pub name: String,
    pub description: String,
    props: BTreeMap<String, Prop>,
    body: Value,
    example: Example,
}

/// The built-in components, as JSON (for the API and the `components` action).
pub static BUILTIN_JSON: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("widget_components.json")).expect("valid components"));

static BUILTIN: LazyLock<Vec<Arc<Component>>> = LazyLock::new(|| {
    BUILTIN_JSON
        .iter()
        .map(|c| {
            let s = |k: &str| c[k].as_str().unwrap_or_default();
            Arc::new(
                Component::parse(s("name"), s("description"), &c["props"], &c["body"], &c["example"])
                    .expect("valid component"),
            )
        })
        .collect()
});

/// The components a layout may use: a person's own, then the built-in ones. (Nobody can
/// make one with a built-in's name, but a later version may add a built-in one of theirs
/// already has, and theirs keeps working.)
#[derive(Clone, Default)]
pub struct Library {
    own: Vec<Arc<Component>>,
}

impl Library {
    fn get(&self, name: &str) -> Option<&Arc<Component>> {
        self.own.iter().chain(BUILTIN.iter()).find(|c| c.name == name)
    }

    fn names(&self) -> String {
        self.own.iter().chain(BUILTIN.iter()).map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    /// The library with `c` added, or in the place of the one with its name.
    fn with(&self, c: Component) -> Library {
        let mut own: Vec<_> = self.own.iter().filter(|o| o.name != c.name).cloned().collect();
        own.push(Arc::new(c));
        Library { own }
    }

    /// Whether one of the components `used` is `name`, or uses it through others.
    fn reaches(&self, used: BTreeSet<String>, name: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut next: Vec<String> = used.into_iter().collect();
        while let Some(n) = next.pop() {
            if n == name {
                return true;
            }
            if let Some(c) = self.get(&n) {
                if seen.insert(n) {
                    next.extend(c.uses());
                }
            }
        }
        false
    }

    /// One line for each component, for the guide.
    pub fn summary(&self) -> String {
        let mut out = String::from("Built in:\n");
        for c in BUILTIN.iter() {
            out.push_str(&c.line());
        }
        if !self.own.is_empty() {
            out.push_str("\nMade by agents for this person:\n");
            for c in &self.own {
                out.push_str(&c.line());
            }
        }
        out
    }
}

/// The names of the components a layout or a node uses directly.
pub fn uses(v: &Value) -> BTreeSet<String> {
    fn walk(v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            Value::Object(o) => {
                if o.get("type").and_then(Value::as_str) == Some("component") {
                    out.extend(o.get("name").and_then(Value::as_str).map(String::from));
                }
                o.values().for_each(|v| walk(v, out));
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(v, &mut out);
    out
}

fn identifier(s: &str, max: usize) -> bool {
    s.len() <= max
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Component {
    /// Read a definition and check each part by itself; [`Component::check`] checks that it draws.
    pub fn parse(
        name: &str,
        description: &str,
        props: &Value,
        body: &Value,
        example: &Value,
    ) -> Result<Component, String> {
        if !identifier(name, MAX_NAME) {
            return Err(format!(
                "a component's name is lowercase letters, digits and _, starting with a letter, up to {MAX_NAME}: {name:?} is not"
            ));
        }
        if description.trim().is_empty() {
            return Err("description is required: one line on what the component shows and when to use it".into());
        }
        for (what, v) in [("props", props), ("body", body), ("example", example)] {
            let size = v.to_string().len();
            if size > MAX_PART {
                return Err(format!("the component's {what} is {size} bytes; keep it under {MAX_PART}"));
            }
        }
        if !body.is_object() {
            return Err("component.body is required: the node it draws".into());
        }
        let parsed: BTreeMap<String, Prop> = match props {
            Value::Null => Default::default(),
            v => serde_json::from_value(v.clone()).map_err(|e| {
                format!("component.props is {{name: {{type, description, required, default, options}}}}: {e}")
            })?,
        };
        if parsed.len() > MAX_PROPS {
            return Err(format!("a component takes at most {MAX_PROPS} props"));
        }
        for (n, p) in &parsed {
            p.check(n)?;
        }
        let example: Example = match example {
            Value::Null => return Err("component.example is required: {props, data, family} that show it".into()),
            v => serde_json::from_value(v.clone())
                .map_err(|e| format!("component.example is {{props, data, family}}: {e}"))?,
        };
        if !FAMILIES.contains(&example.family.as_str()) {
            return Err(format!("unknown family {:?} in the example: use {}", example.family, FAMILIES.join(", ")));
        }
        Ok(Component {
            name: name.into(),
            description: description.trim().chars().take(MAX_DESCRIPTION).collect(),
            props: parsed,
            body: body.clone(),
            example,
        })
    }

    /// The components it uses directly, in its body and its example.
    fn uses(&self) -> BTreeSet<String> {
        let mut used = uses(&self.body);
        self.example.props.values().for_each(|v| used.extend(uses(v)));
        used
    }

    /// Check a component an agent made: it reads only its props, and it draws with its
    /// example and with nothing but its required props. Returns the props it never uses.
    fn check(&self, lib: &Library) -> Result<Vec<String>, String> {
        if BUILTIN.iter().any(|c| c.name == self.name) || widgets::NODE_TYPES.contains(&self.name.as_str()) {
            return Err(format!("{} is a built-in name; choose another", self.name));
        }
        let mut read = BTreeSet::new();
        bindings_in(&self.body, &mut read);
        let mut used = BTreeSet::new();
        for path in &read {
            match path.strip_prefix("props.").map(|p| p.split('.').next().unwrap_or_default()) {
                Some(p) if self.props.contains_key(p) => {
                    used.insert(p.to_string());
                }
                Some(p) => return Err(format!("the body reads {{{{props.{p}}}}}, but props has no {p}")),
                None if of_item(path) => {}
                None => {
                    return Err(format!(
                        "the body reads {{{{{path}}}}}: a component sees only its props, not the widget's data. \
                         Add a prop, read it as {{{{props.name}}}}, and give {{{{{path}}}}} where the component is used"
                    ))
                }
            }
        }
        for (n, p) in &self.props {
            let mut read = BTreeSet::new();
            p.default.iter().for_each(|d| bindings_in(d, &mut read));
            if let Some(path) = read.iter().find(|p| !of_item(p)) {
                return Err(format!("the default of props.{n} may bind only to {{{{item}}}}, not to {{{{{path}}}}}"));
            }
        }
        let lib = lib.with(self.clone());
        let (layout, data) = self.preview();
        let c = compose(&layout, &data, &lib).map_err(|e| format!("with its example: {e}"))?;
        if !c.check.missing.is_empty() {
            return Err(format!("example.data has no value for {}", c.check.missing.join(", ")));
        }
        let mut least = self.clone();
        least.example.props.retain(|k, _| self.props.get(k).is_some_and(|p| p.required));
        let (layout, data) = least.preview();
        compose(&layout, &data, &lib).map_err(|e| format!("with only its required props: {e}"))?;
        Ok(self.props.keys().filter(|p| !used.contains(*p)).cloned().collect())
    }

    /// A widget that shows its example: the layout, still with the component, and its data.
    fn preview(&self) -> (Value, Value) {
        let family = self.example.family.as_str();
        let node = json!({ "type": "component", "name": self.name, "props": self.example.props });
        let body = if ["circular", "rectangular", "inline"].contains(&family) {
            node
        } else {
            json!({ "type": "vstack", "children": [node] })
        };
        (json!({ "families": [family], "tint": "#7DB4FF", "body": body }), Value::Object(self.example.data.clone()))
    }

    /// The preview drawn, as clients show it.
    pub fn preview_json(&self, lib: &Library) -> Value {
        let (layout, data) = self.preview();
        match compose(&layout, &data, lib) {
            Ok(c) => json!({ "layout": c.layout, "data": data, "family": self.example.family }),
            Err(_) => Value::Null,
        }
    }

    /// `name: what it is. Props: a* (text), b (color, default accent)`, `*` marking the required.
    fn line(&self) -> String {
        let mut props: Vec<_> = self.props.iter().collect();
        props.sort_by_key(|(_, p)| !p.required);
        let props: Vec<String> = props.iter().map(|(n, p)| p.signature(n)).collect();
        format!(
            "- {}: {} Props: {}\n",
            self.name,
            self.description,
            if props.is_empty() { "none".into() } else { props.join("; ") }
        )
    }
}

/// `item`, `index` or a field of the item: what a list gives the node it repeats.
fn of_item(path: &str) -> bool {
    path == "item" || path == "index" || path.starts_with("item.")
}

fn bindings_in(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => out.extend(widgets::bindings(s)),
        Value::Array(a) => a.iter().for_each(|v| bindings_in(v, out)),
        Value::Object(o) => o.values().for_each(|v| bindings_in(v, out)),
        _ => {}
    }
}

impl Prop {
    fn slot(&self) -> bool {
        self.ty == "node" || self.ty == "nodes"
    }

    /// Check the prop itself, declared as `name`.
    fn check(&self, name: &str) -> Result<(), String> {
        if !identifier(name, MAX_NAME) {
            return Err(format!("a prop's name is lowercase letters, digits and _: {name:?} is not"));
        }
        if !PROP_TYPES.contains(&self.ty.as_str()) {
            return Err(format!("props.{name}: unknown type {:?}; use {}", self.ty, PROP_TYPES.join(", ")));
        }
        if (self.ty == "choice") == self.options.is_empty() {
            return Err(format!("props.{name}: options lists the values of a choice, and only of a choice"));
        }
        match &self.default {
            Some(_) if self.required => Err(format!("props.{name} has a default, so it is not required")),
            Some(_) if self.slot() => Err(format!("props.{name}: a {} has no default", self.ty)),
            Some(d) => self.accepts(name, d),
            None => Ok(()),
        }
    }

    /// Check a value given for it (nodes are checked as they are drawn).
    fn accepts(&self, name: &str, v: &Value) -> Result<(), String> {
        let binding = v.as_str().is_some_and(|s| widgets::whole_binding(s).is_some());
        let (ok, takes) = match self.ty.as_str() {
            "text" => (v.is_string() || v.is_number(), "text, with bindings in it if you like".into()),
            "number" => (v.is_number() || binding, "a number or one binding".into()),
            "boolean" => (v.is_boolean() || binding, "true, false or one binding".into()),
            "color" => return widgets::color(v.as_str().unwrap_or_default(), &format!("prop {name}")),
            "icon" => (
                binding || v.as_str().is_some_and(|s| ICONS.contains(&s)),
                "an icon name (the guide lists them) or one binding".into(),
            ),
            "list" => (v.is_array() || binding, "a list or one binding".into()),
            "date" => (v.is_string(), "an ISO 8601 time or one binding".into()),
            "choice" => (
                v.as_str().is_some_and(|s| self.options.iter().any(|o| o == s)),
                format!("one of {}, not a binding", self.options.join(", ")),
            ),
            _ => (true, String::new()),
        };
        if ok {
            Ok(())
        } else {
            Err(format!("prop {name} is {takes}; got {v}"))
        }
    }

    /// An accepted value as nodes take it: text is a string, also when it was given as a number.
    fn typed(&self, v: Value) -> Value {
        match v {
            Value::Number(n) if self.ty == "text" => json!(n.to_string()),
            v => v,
        }
    }

    fn signature(&self, name: &str) -> String {
        let ty = if self.ty == "choice" { self.options.join(" | ") } else { self.ty.clone() };
        let default = match &self.default {
            Some(Value::String(s)) => format!(", default {s}"),
            Some(v) => format!(", default {v}"),
            None => String::new(),
        };
        let about: String = self.description.chars().take(MAX_DESCRIPTION).collect();
        let about = if about.is_empty() { about } else { format!(": {about}") };
        format!("{name}{} ({ty}{default}{about})", if self.required { "*" } else { "" })
    }
}

/// A layout ready to store.
pub struct Composed {
    /// With its components replaced by the nodes they draw.
    pub layout: Value,
    /// As written, when it uses components.
    pub source: Option<Value>,
    pub check: Check,
}

/// Check a layout and replace the components in it.
pub fn compose(written: &Value, data: &Value, lib: &Library) -> Result<Composed, String> {
    if uses(written).is_empty() {
        return Ok(Composed { check: widgets::check(written, data)?, layout: written.clone(), source: None });
    }
    let size = written.to_string().len();
    if size > MAX_LAYOUT {
        return Err(format!("the layout is {size} bytes; keep it under {MAX_LAYOUT}"));
    }
    let mut layout = written.as_object().ok_or("the layout must be a JSON object with a body")?.clone();
    let mut expand = Expand { lib, nodes: 0, bytes: 0, stack: Vec::new() };
    for k in std::iter::once("body").chain(FAMILIES.iter().copied()) {
        if let Some(n) = layout.get_mut(k) {
            *n = expand.node(n, None, 0).map_err(|e| format!("{k}: {e}"))?.unwrap_or_else(nothing);
        }
    }
    let layout = Value::Object(layout);
    let check = widgets::check(&layout, data)?;
    Ok(Composed { layout, source: Some(written.clone()), check })
}

/// Drawn where a node must be, when a component left it out.
fn nothing() -> Value {
    json!({ "type": "spacer", "size": 0 })
}

/// The key a node cannot do without. A node whose key is a prop nobody gave is left out,
/// so a component's optional parts need no `if`.
fn essential(ty: &str) -> &'static str {
    match ty {
        "text" => "text",
        "icon" => "name",
        "gauge" | "progress" => "value",
        "chart" => "values",
        "list" => "items",
        "date" => "at",
        _ => "",
    }
}

/// The props one use of a component has: given or by default, with the caller's own props
/// already filled in and its nodes already drawn.
type Given = Map<String, Value>;

struct Expand<'a> {
    lib: &'a Library,
    nodes: usize,
    /// What props put in so far. Each use may repeat what it was given, so a few nested
    /// components could otherwise write a layout without end.
    bytes: usize,
    /// The components being drawn, outermost first.
    stack: Vec<String>,
}

impl Expand<'_> {
    /// Draw a node: in a component's body with the props `given`, in the widget's layout
    /// without. None when it is left out.
    fn node(&mut self, n: &Value, given: Option<&Given>, depth: usize) -> Result<Option<Value>, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!("the layout has more than {MAX_NODES} nodes, counting those its components draw"));
        }
        if depth > MAX_DEPTH {
            return Err(format!("nodes nest deeper than {MAX_DEPTH} levels, counting those components draw"));
        }
        let o = n.as_object().ok_or("each node is a JSON object with a type")?;
        let ty = o.get("type").and_then(Value::as_str).unwrap_or_default();
        let mut out = Map::new();
        match self.condition(o.get("if"), given)? {
            Condition::Never => return Ok(None),
            Condition::Always => {}
            Condition::When(v) => {
                out.insert("if".into(), v);
            }
        }
        if ty == "component" {
            return self.component(o, out.remove("if"), given, depth);
        }
        for (k, v) in o {
            let v = match k.as_str() {
                "if" => continue,
                "type" => v.clone(),
                "children" => Value::Array(self.children(v, given, depth + 1)?),
                "item" => match v {
                    Value::String(s) => self.fill(s, given)?.unwrap_or_else(nothing),
                    v => self.node(v, given, depth + 1)?.unwrap_or_else(nothing),
                },
                k => match self.value(v, given)? {
                    Some(v) => v,
                    None if k == essential(ty) => return Ok(None),
                    None => continue,
                },
            };
            out.insert(k.clone(), v);
        }
        Ok(Some(Value::Object(out)))
    }

    /// The children of a stack, or the nodes given for a prop. `{{props.name}}` among them,
    /// or in place of the list, is the nodes that prop has.
    fn children(&mut self, v: &Value, given: Option<&Given>, depth: usize) -> Result<Vec<Value>, String> {
        let one = std::slice::from_ref(v);
        let mut out = Vec::new();
        for c in v.as_array().map_or(one, Vec::as_slice) {
            match c {
                Value::String(s) => match self.fill(s, given)? {
                    Some(Value::Array(nodes)) => out.extend(nodes),
                    Some(node) => out.push(node),
                    None => {}
                },
                c => out.extend(self.node(c, given, depth)?),
            }
        }
        Ok(out)
    }

    /// Draw one use of a component.
    fn component(
        &mut self,
        o: &Map<String, Value>,
        cond: Option<Value>,
        given: Option<&Given>,
        depth: usize,
    ) -> Result<Option<Value>, String> {
        let name = o.get("name").and_then(Value::as_str).ok_or("a component node needs a name")?;
        if let Some(k) = o.keys().find(|k| *k != "name" && *k != "props" && !widgets::COMMON.contains(&k.as_str())) {
            return Err(format!("component {name} has no key {k:?}; what it shows goes in its props"));
        }
        let lib = self.lib;
        let c =
            lib.get(name).ok_or_else(|| format!("there is no component {name:?}; there are {}", lib.names()))?.clone();
        if self.stack.iter().any(|s| s == name) {
            return Err(format!("component {name} uses itself ({} › {name})", self.stack.join(" › ")));
        }
        if self.stack.len() >= MAX_NEST {
            return Err(format!("components use each other more than {MAX_NEST} deep ({})", self.stack.join(" › ")));
        }
        let in_component = |e: String| format!("component {name}: {e}");
        let mut own = Map::new();
        let props = match o.get("props") {
            None | Some(Value::Null) => &Map::new(),
            Some(Value::Object(p)) => p,
            Some(_) => return Err(in_component("props is a JSON object".into())),
        };
        for (k, v) in props {
            let p = c.props.get(k).ok_or_else(|| {
                let takes: Vec<&str> = c.props.keys().map(String::as_str).collect();
                in_component(format!("there is no prop {k:?}; it takes {}", takes.join(", ")))
            })?;
            let v = match p.ty.as_str() {
                _ if v.is_null() => None,
                "nodes" => Some(Value::Array(self.children(v, given, depth + 1)?)),
                "node" => {
                    let mut nodes = self.children(v, given, depth + 1)?;
                    if nodes.len() > 1 {
                        return Err(in_component(format!("prop {k} is one node; put several in a vstack or hstack")));
                    }
                    nodes.pop()
                }
                _ => self.value(v, given)?,
            };
            if let Some(v) = v {
                p.accepts(k, &v).map_err(in_component)?;
                own.insert(k.clone(), p.typed(v));
            }
        }
        for (k, p) in &c.props {
            if own.contains_key(k) {
                continue;
            }
            if p.required {
                return Err(in_component(format!("it needs the prop {}", p.signature(k))));
            }
            if let Some(d) = &p.default {
                own.insert(k.clone(), p.typed(d.clone()));
            }
        }
        self.stack.push(name.to_string());
        let drawn = self.node(&c.body, Some(&own), depth);
        self.stack.pop();
        let Some(mut drawn) = drawn.map_err(in_component)? else { return Ok(None) };
        // The keys every node has work on a component too: they go on the node it draws.
        for k in widgets::COMMON.iter().filter(|k| !["type", "if"].contains(k)) {
            if let Some(v) = o.get(*k) {
                if let Some(v) = self.value(v, given)? {
                    drawn[*k] = v;
                }
            }
        }
        widgets::check_node(&drawn).map_err(in_component)?;
        match cond {
            None => {}
            // Both the use and the node it draws have a condition: one node each.
            Some(cond) if drawn.get("if").is_some() => {
                let grow = drawn["grow"] == json!(true);
                drawn = json!({ "type": "vstack", "if": cond, "children": [drawn] });
                if grow {
                    drawn["grow"] = json!(true);
                }
            }
            Some(cond) => drawn["if"] = cond,
        }
        Ok(Some(drawn))
    }

    fn value(&mut self, v: &Value, given: Option<&Given>) -> Result<Option<Value>, String> {
        match v {
            Value::String(s) => self.fill(s, given),
            v => Ok(Some(v.clone())),
        }
    }

    /// Fill in `{{props.…}}` in a string of a component's body. One that is nothing else
    /// becomes the prop's value, whatever its type; None when nobody gave that prop.
    fn fill(&mut self, s: &str, given: Option<&Given>) -> Result<Option<Value>, String> {
        let Some(given) = given else { return Ok(Some(json!(s))) };
        let out = if let Some(path) = widgets::whole_binding(s).and_then(|p| p.strip_prefix("props.")) {
            match prop(given, path)? {
                Some(v) => v,
                None => return Ok(None),
            }
        } else {
            let mut err = None;
            let text = widgets::binding_re().replace_all(s, |c: &regex::Captures| {
                let Some(path) = c[1].strip_prefix("props.") else { return c[0].to_string() };
                match prop(given, path) {
                    Ok(None) => String::new(),
                    Ok(Some(Value::String(s))) => s,
                    Ok(Some(v)) if v.is_number() || v.is_boolean() => v.to_string(),
                    Ok(Some(_)) => {
                        err = Some(format!("props.{path} is not text, so it cannot be part of {s:?}"));
                        String::new()
                    }
                    Err(e) => {
                        err = Some(e);
                        String::new()
                    }
                }
            });
            let text = json!(text);
            if let Some(e) = err {
                return Err(e);
            }
            text
        };
        self.bytes += match &out {
            Value::String(s) => s.len(),
            v => v.to_string().len(),
        };
        if self.bytes > 4 * MAX_LAYOUT {
            return Err("its components draw too much; use fewer, or give them less".into());
        }
        Ok(Some(out))
    }

    /// A node's `if`, as far as its props already decide it.
    fn condition(&mut self, v: Option<&Value>, given: Option<&Given>) -> Result<Condition, String> {
        let Some(v) = v else { return Ok(Condition::Always) };
        let is_prop = |s: &str| widgets::whole_binding(s).is_some_and(|p| p.starts_with("props."));
        if given.is_none() || !v.as_str().is_some_and(is_prop) {
            return Ok(Condition::When(v.clone()));
        }
        Ok(match self.value(v, given)? {
            // Still a binding to the widget's data: it is decided when the widget draws.
            Some(Value::String(s)) if widgets::whole_binding(&s).is_some() => Condition::When(json!(s)),
            Some(v) if truthy(&v) => Condition::Always,
            _ => Condition::Never,
        })
    }
}

enum Condition {
    Always,
    Never,
    When(Value),
}

/// What an `if` counts as true, as the clients do.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}

/// `name` or `name.field` among the props given. A field of a prop that is a binding is a
/// binding to that field.
fn prop(given: &Given, path: &str) -> Result<Option<Value>, String> {
    let (name, rest) = path.split_once('.').map_or((path, None), |(n, r)| (n, Some(r)));
    let Some(v) = given.get(name) else { return Ok(None) };
    let Some(rest) = rest else { return Ok(Some(v.clone())) };
    match v {
        Value::String(s) => match widgets::whole_binding(s) {
            Some(p) => Ok(Some(json!(format!("{{{{{p}.{rest}}}}}")))),
            None => Err(format!("props.{name} is text, so it has no field {rest}")),
        },
        v => Ok(widgets::lookup(v, rest).cloned()),
    }
}

// ----- Stored components -----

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
    pub props: Value,
    pub body: Value,
    pub example: Value,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Select [`Row`]s; add WHERE and ORDER BY.
pub fn select() -> &'static str {
    "SELECT c.id, c.org_id, c.user_id, c.agent_id, a.name AS agent_name, a.character, a.character_color, c.session_id,
            c.name, c.description, c.props, c.body, c.example, c.created_at, c.updated_at
     FROM widget_components c LEFT JOIN agents a ON a.id = c.agent_id"
}

impl Row {
    fn component(&self) -> Result<Component, String> {
        Component::parse(&self.name, &self.description, &self.props, &self.body, &self.example)
    }

    pub fn json(&self, lib: &Library) -> Value {
        json!({
            "id": self.id, "name": self.name, "description": self.description, "builtin": false,
            "props": self.props, "body": self.body, "example": self.example,
            "preview": self.component().map(|c| c.preview_json(lib)).unwrap_or_default(),
            "agent": self.agent_id.map(|id| json!({ "id": id, "name": self.agent_name, "character": self.character,
                                                    "character_color": self.character_color })),
            "session_id": self.session_id, "created_at": self.created_at, "updated_at": self.updated_at,
        })
    }
}

/// The built-in components in the form of [`Row::json`].
pub fn builtin_json() -> &'static [Value] {
    static JSON: LazyLock<Vec<Value>> = LazyLock::new(|| {
        let none = Library::default();
        BUILTIN_JSON
            .iter()
            .zip(BUILTIN.iter())
            .map(|(v, c)| {
                let mut v = v.clone();
                v["builtin"] = json!(true);
                v["preview"] = c.preview_json(&none);
                for k in ["id", "agent", "session_id", "created_at", "updated_at"] {
                    v[k] = Value::Null;
                }
                v
            })
            .collect()
    });
    &JSON
}

/// Until the transaction ends, no one else changes this person's components or saves a
/// layout drawn with them.
pub async fn lock(db: &mut PgConnection, user: Uuid, org: Uuid) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("widget_components {user} {org}"))
        .execute(db)
        .await?;
    Ok(())
}

pub async fn rows(db: &mut PgConnection, user: Uuid, org: Uuid) -> sqlx::Result<Vec<Row>> {
    sqlx::query_as(&format!("{} WHERE c.user_id = $1 AND c.org_id = $2 ORDER BY c.name", select()))
        .bind(user)
        .bind(org)
        .fetch_all(db)
        .await
}

pub fn library_of(rows: &[Row]) -> Library {
    let own = rows
        .iter()
        .filter_map(|r| match r.component() {
            Ok(c) => Some(Arc::new(c)),
            Err(e) => {
                tracing::warn!(component = %r.id, "widget component cannot be read: {e}");
                None
            }
        })
        .collect();
    Library { own }
}

pub async fn library(db: &mut PgConnection, user: Uuid, org: Uuid) -> sqlx::Result<Library> {
    Ok(library_of(&rows(db, user, org).await?))
}

fn db_err(e: sqlx::Error) -> String {
    format!("widget component failed: {e}")
}

/// Who a component is for, and the agent and chat that make it.
pub struct Maker {
    pub org: Uuid,
    pub user: Uuid,
    pub agent: Uuid,
    pub session: Uuid,
}

pub struct Saved {
    pub id: Uuid,
    /// Props its body never reads.
    pub unused: Vec<String>,
    /// Widgets drawn again because they use it.
    pub widgets: Vec<String>,
}

/// Store a new component. Runs in a transaction that holds [`lock`].
pub async fn create(db: &mut PgConnection, by: &Maker, c: Component, parts: Parts<'_>) -> Result<Saved, String> {
    let rows = rows(db, by.user, by.org).await.map_err(db_err)?;
    if rows.len() as i64 >= MAX_PER_USER {
        return Err(format!("there are already {MAX_PER_USER} components, the most one person may have"));
    }
    if rows.iter().any(|r| r.name == c.name) {
        return Err(format!("there is already a component {}; use it, or choose another name", c.name));
    }
    let unused = c.check(&library_of(&rows))?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO widget_components (id, org_id, user_id, agent_id, session_id, name, description, props, body, example)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(by.org)
    .bind(by.user)
    .bind(by.agent)
    .bind(by.session)
    .bind(&c.name)
    .bind(&c.description)
    .bind(parts.props()?)
    .bind(parts.body()?)
    .bind(parts.example()?)
    .execute(db)
    .await
    .map_err(db_err)?;
    Ok(Saved { id, unused, widgets: Vec::new() })
}

/// The JSON a component is stored as.
#[derive(Clone, Copy)]
pub struct Parts<'a> {
    pub props: &'a Value,
    pub body: &'a Value,
    pub example: &'a Value,
}

impl Parts<'_> {
    fn props(&self) -> Result<Value, String> {
        if self.props.is_null() {
            return Ok(json!({}));
        }
        pg_json(self.props).map_err(|e| e.to_string())
    }
    fn body(&self) -> Result<Value, String> {
        pg_json(self.body).map_err(|e| e.to_string())
    }
    fn example(&self) -> Result<Value, String> {
        pg_json(self.example).map_err(|e| e.to_string())
    }
}

/// Change the component `row` to `c` (same name) and draw the widgets that use it again.
/// Refused when another component or a widget would no longer draw. Runs in a
/// transaction that holds [`lock`].
pub async fn update(db: &mut PgConnection, row: &Row, c: Component, parts: Parts<'_>) -> Result<Saved, String> {
    let old = library(db, row.user_id, row.org_id).await.map_err(db_err)?;
    let unused = c.check(&old)?;
    let name = c.name.clone();
    let description = c.description.clone();
    let lib = old.with(c);
    for o in lib.own.iter().filter(|o| o.name != name && lib.reaches(o.uses(), &name)) {
        o.check(&lib).map_err(|e| format!("component {} uses it and would no longer draw: {e}", o.name))?;
    }
    let widgets: Vec<(Uuid, String, Value, Value, Value)> = sqlx::query_as(
        "SELECT id, name, source, layout, data FROM widgets
         WHERE user_id = $1 AND org_id = $2 AND source IS NOT NULL ORDER BY created_at",
    )
    .bind(row.user_id)
    .bind(row.org_id)
    .fetch_all(&mut *db)
    .await
    .map_err(db_err)?;
    let mut redrawn = Vec::new();
    for (id, widget, source, layout, data) in widgets {
        if !lib.reaches(uses(&source), &name) {
            continue;
        }
        let new = compose(&source, &data, &lib)
            .map_err(|e| {
                format!(
                    "the widget {widget} (id {id}) uses it and would no longer draw: {e}\n\
                     Keep what it uses (a new prop can be optional), or make a component with another name."
                )
            })?
            .layout;
        if new == layout {
            continue;
        }
        sqlx::query("UPDATE widgets SET layout = $2, updated_at = now() WHERE id = $1")
            .bind(id)
            .bind(pg_json(&new).map_err(|e| e.to_string())?)
            .execute(&mut *db)
            .await
            .map_err(db_err)?;
        redrawn.push(widget);
    }
    sqlx::query(
        "UPDATE widget_components SET description = $2, props = $3, body = $4, example = $5, updated_at = now() WHERE id = $1",
    )
    .bind(row.id)
    .bind(&description)
    .bind(parts.props()?)
    .bind(parts.body()?)
    .bind(parts.example()?)
    .execute(db)
    .await
    .map_err(db_err)?;
    Ok(Saved { id: row.id, unused, widgets: redrawn })
}

/// Delete a component. Widgets that use it stay as they look now, as plain layouts;
/// while another component uses it, it cannot go. Returns the widgets that used it. Runs
/// in a transaction that holds [`lock`].
pub async fn delete(db: &mut PgConnection, row: &Row) -> Result<Vec<String>, String> {
    let lib = library(db, row.user_id, row.org_id).await.map_err(db_err)?;
    let users: Vec<&str> = lib
        .own
        .iter()
        .filter(|c| c.name != row.name && c.uses().contains(&row.name))
        .map(|c| c.name.as_str())
        .collect();
    if !users.is_empty() {
        return Err(format!("{} is used by the component {}; change or delete that first", row.name, users.join(", ")));
    }
    let widgets = used_by(db, row.user_id, row.org_id).await.map_err(db_err)?;
    let mut names = Vec::new();
    for (id, widget, used) in widgets {
        if used.contains(&row.name) {
            sqlx::query("UPDATE widgets SET source = NULL WHERE id = $1")
                .bind(id)
                .execute(&mut *db)
                .await
                .map_err(db_err)?;
            names.push(widget);
        }
    }
    sqlx::query("DELETE FROM widget_components WHERE id = $1").bind(row.id).execute(db).await.map_err(db_err)?;
    Ok(names)
}

/// A person's widgets that use components: id, name and the components in their layouts.
pub async fn used_by(
    db: &mut PgConnection,
    user: Uuid,
    org: Uuid,
) -> sqlx::Result<Vec<(Uuid, String, BTreeSet<String>)>> {
    let rows: Vec<(Uuid, String, Value)> = sqlx::query_as(
        "SELECT id, name, source FROM widgets WHERE user_id = $1 AND org_id = $2 AND source IS NOT NULL ORDER BY created_at",
    )
    .bind(user)
    .bind(org)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(id, name, source)| (id, name, uses(&source))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(props: Value, body: Value, example: Value) -> Component {
        named("tile", props, body, example)
    }

    fn named(name: &str, props: Value, body: Value, example: Value) -> Component {
        Component::parse(name, "A test component", &props, &body, &example).unwrap()
    }

    fn body(node: Value) -> Value {
        json!({ "body": node })
    }

    fn draw(lib: &Library, node: Value) -> Result<Value, String> {
        compose(&body(node), &json!({}), lib).map(|c| c.layout["body"].clone())
    }

    /// Every built-in component draws with its example, which has all its data, and with
    /// only its required props, and reads each of its props.
    #[test]
    fn builtins_are_valid() {
        let lib = Library::default();
        for c in BUILTIN.iter() {
            // Under another name: the names of the built-in ones are taken.
            let mut c = Component::clone(c);
            c.name = format!("my_{}", c.name);
            let unused = c.check(&lib).unwrap_or_else(|e| panic!("{}: {e}", c.name));
            assert!(unused.is_empty(), "{} never reads {unused:?}", c.name);
        }
        for v in builtin_json() {
            assert!(v["preview"]["layout"]["body"].is_object(), "{} has no preview", v["name"]);
            assert_eq!(uses(&v["preview"]["layout"]), BTreeSet::new());
        }
        // The panel says what each is for in the person's language.
        for lang in ["en", "ko"] {
            let path = format!("{}/../../web/src/i18n/{lang}.ts", env!("CARGO_MANIFEST_DIR"));
            let strings = std::fs::read_to_string(path).unwrap();
            for c in BUILTIN.iter() {
                let key = format!("\"widgets.component.{}\"", c.name);
                assert!(strings.contains(&key), "{lang}.ts has no {key}");
            }
        }
    }

    /// The whole widget the guide shows is one the server takes.
    #[test]
    fn the_guides_example_is_valid() {
        let guide = widgets::guide(&Library::default());
        let start = guide.find("{ \"families\": [\"medium\"], \"tint\"").expect("the example");
        let layout: Value =
            serde_json::Deserializer::from_str(&guide[start..]).into_iter::<Value>().next().unwrap().unwrap();
        let c = compose(&layout, &json!({}), &Library::default()).unwrap();
        assert_eq!(c.check.missing, ["cpu", "cpu_text", "mem", "mem_text", "uptime"]);
        assert!(guide.contains("- metric: ") && guide.contains("label* (text)"));
    }

    #[test]
    fn a_layout_without_components_is_stored_as_written() {
        let l = body(json!({ "type": "text", "text": "{{props.x}}" }));
        let c = compose(&l, &json!({ "props": { "x": 1 } }), &Library::default()).unwrap();
        assert_eq!((c.layout, c.source), (l, None));
        assert!(c.check.missing.is_empty());
    }

    #[test]
    fn props_fill_the_body_and_keep_their_types() {
        let lib = Library::default().with(part(
            json!({
                "label": { "type": "text", "required": true }, "value": { "type": "number", "required": true },
                "unit": { "type": "text" }, "color": { "type": "color", "default": "green" },
                "size": { "type": "number" }, "place": { "type": "text" }
            }),
            json!({ "type": "vstack", "children": [
                { "type": "text", "text": "{{props.label}}: {{props.value}}{{props.unit}}", "size": "{{props.size}}", "color": "{{props.color}}" },
                { "type": "gauge", "value": "{{props.value}}" },
                { "type": "text", "text": "{{props.label}}" },
                { "type": "text", "text": "{{props.place.name}}" }
            ] }),
            json!({}),
        ));
        let use_ = |props: Value| json!({ "type": "component", "name": "tile", "props": props });
        // A binding given is bound where the prop goes; a prop not given leaves its key out.
        assert_eq!(
            draw(&lib, use_(json!({ "label": 7, "value": "{{cpu}}", "unit": "%", "place": "{{city}}" }))).unwrap(),
            json!({ "type": "vstack", "children": [
                { "type": "text", "text": "7: {{cpu}}%", "color": "green" },
                { "type": "gauge", "value": "{{cpu}}" },
                { "type": "text", "text": "7" },
                { "type": "text", "text": "{{city.name}}" }
            ] })
        );
        // The text whose prop is missing goes altogether.
        assert_eq!(
            draw(&lib, use_(json!({ "label": "a", "value": 0.5, "size": 20 }))).unwrap()["children"],
            json!([
                { "type": "text", "text": "a: 0.5", "size": 20, "color": "green" },
                { "type": "gauge", "value": 0.5 },
                { "type": "text", "text": "a" }
            ])
        );
        let err = |props: Value| draw(&lib, use_(props)).unwrap_err();
        assert!(err(json!({ "label": "a" })).contains("needs the prop value* (number)"));
        assert!(err(json!({ "label": "a", "value": 1, "colour": "red" })).contains("no prop \"colour\""));
        assert!(err(json!({ "label": "a", "value": "high" })).contains("prop value is a number or one binding"));
        assert!(err(json!({ "label": "a", "value": 1, "color": "mauve" })).contains("not a colour"));
        assert!(err(json!({ "label": "a", "value": 1, "size": 900 })).contains("component tile: text.size"));
        assert!(err(json!({ "label": "a", "value": 1, "place": "Seoul" })).contains("no field name"));
        assert!(draw(&lib, json!({ "type": "component", "name": "nope" }))
            .unwrap_err()
            .contains("there are tile, header"));
        assert!(draw(&lib, json!({ "type": "component", "name": "tile", "label": "a" }))
            .unwrap_err()
            .contains("goes in its props"));
    }

    #[test]
    fn conditions_are_settled_where_props_decide_them() {
        let lib = Library::default().with(part(
            json!({ "on": { "type": "boolean" } }),
            json!({ "type": "vstack", "children": [{ "type": "divider", "if": "{{props.on}}" }] }),
            json!({}),
        ));
        let kids = |props: Value| {
            draw(&lib, json!({ "type": "component", "name": "tile", "props": props })).unwrap()["children"].clone()
        };
        assert_eq!(kids(json!({})), json!([]));
        assert_eq!(kids(json!({ "on": false })), json!([]));
        assert_eq!(kids(json!({ "on": true })), json!([{ "type": "divider" }]));
        assert_eq!(kids(json!({ "on": "{{open}}" })), json!([{ "type": "divider", "if": "{{open}}" }]));
        // A use's own `if` and other common keys go on the node it draws, and two
        // conditions on two nodes.
        assert_eq!(
            draw(&lib, json!({ "type": "component", "name": "tile", "if": "{{a}}", "grow": true, "padding": 4 }))
                .unwrap(),
            json!({ "type": "vstack", "children": [], "if": "{{a}}", "grow": true, "padding": 4 })
        );
        let lib = Library::default().with(part(
            json!({ "on": { "type": "boolean" } }),
            json!({ "type": "divider", "if": "{{props.on}}" }),
            json!({}),
        ));
        assert_eq!(
            draw(&lib, json!({ "type": "component", "name": "tile", "if": "{{a}}", "props": { "on": "{{b}}" } }))
                .unwrap(),
            json!({ "type": "vstack", "if": "{{a}}", "children": [{ "type": "divider", "if": "{{b}}" }] })
        );
        // A top node a component left out still leaves a widget that draws.
        assert_eq!(draw(&lib, json!({ "type": "component", "name": "tile" })).unwrap(), nothing());
    }

    #[test]
    fn nodes_go_into_components_and_components_into_lists() {
        let lib = Library::default();
        let c = compose(
            &body(json!({ "type": "component", "name": "card", "props": { "children": [
                { "type": "component", "name": "header", "props": { "title": "{{team}}" } },
                { "type": "list", "items": "{{people}}", "item":
                    { "type": "component", "name": "stat", "props": { "label": "{{item.name}}", "value": "{{item.n}}" } } }
            ] } })),
            &json!({ "team": "Web", "people": [{ "name": "Mina", "n": 3 }] }),
            &lib,
        )
        .unwrap();
        assert!(c.check.missing.is_empty(), "{:?}", c.check.missing);
        let kids = &c.layout["body"]["children"];
        assert_eq!(kids[0]["children"][0]["text"], "{{team}}");
        assert_eq!(kids[1]["item"]["children"][0]["text"], "{{item.n}}");
        // The fields of the data's list are the caller's to name.
        let rows = draw(
            &lib,
            json!({ "type": "component", "name": "rows", "props": { "items": "{{runs}}", "title": "{{item.repo}}" } }),
        );
        assert_eq!(rows.unwrap()["item"]["children"][0]["text"], "{{item.repo}}");
        // One of a layout's sizes may use components too, and errors say which.
        let l = json!({ "body": { "type": "spacer" }, "medium": { "type": "component", "name": "stat" } });
        assert!(compose(&l, &json!({}), &lib).err().unwrap().starts_with("medium: component stat: it needs the prop"));
    }

    #[test]
    fn components_cannot_draw_without_end() {
        let use_ = |name: &str| json!({ "type": "component", "name": name });
        let with = |lib: &Library, name: &str, node: Value| {
            lib.with(named(name, json!({}), json!({ "type": "vstack", "children": node }), json!({})))
        };
        let lib = with(&Library::default(), "a", json!([use_("b")]));
        let lib = with(&lib, "b", json!([use_("a")]));
        assert!(draw(&lib, use_("a")).unwrap_err().contains("uses itself (a › b › a)"));
        // Ten of ten of ten of ten: refused by its nodes long before it is drawn.
        let mut lib = with(&Library::default(), "n0", json!([{ "type": "divider" }]));
        for i in 1..5 {
            lib = with(&lib, &format!("n{i}"), json!(vec![use_(&format!("n{}", i - 1)); 10]));
        }
        assert!(draw(&lib, use_("n4")).unwrap_err().contains("more than 200 nodes"));
        // The same for text that repeats what it is given.
        let twice = |inner: Option<&str>| match inner {
            Some(n) => {
                json!({ "type": "component", "name": n, "props": { "t": "{{props.t}}{{props.t}}{{props.t}}{{props.t}}" } })
            }
            None => json!({ "type": "text", "text": "{{props.t}}" }),
        };
        let mut lib = Library::default();
        for i in 0..6 {
            let inner = (i > 0).then(|| format!("t{}", i - 1));
            lib = lib.with(named(
                &format!("t{i}"),
                json!({ "t": { "type": "text" } }),
                twice(inner.as_deref()),
                json!({}),
            ));
        }
        let big = json!({ "type": "component", "name": "t5", "props": { "t": "x".repeat(20_000) } });
        assert!(draw(&lib, big).unwrap_err().contains("draw too much"));
    }

    #[test]
    fn checks_the_components_agents_make() {
        let lib = Library::default();
        let text = json!({ "type": "text", "text": "{{props.label}}" });
        let label = json!({ "label": { "type": "text", "required": true } });
        let example = json!({ "props": { "label": "a" } });
        assert_eq!(part(label.clone(), text.clone(), example.clone()).check(&lib).unwrap(), Vec::<String>::new());
        let mut two = label.clone();
        two["other"] = json!({ "type": "text" });
        assert_eq!(part(two, text.clone(), example.clone()).check(&lib).unwrap(), ["other"]);

        let err = |c: Component| c.check(&lib).unwrap_err();
        assert!(err(named("metric", label.clone(), text.clone(), example.clone())).contains("built-in name"));
        assert!(err(named("text", label.clone(), text.clone(), example.clone())).contains("built-in name"));
        let reads = |s: &str| part(label.clone(), json!({ "type": "text", "text": s }), example.clone());
        assert!(err(reads("{{temp}}")).contains("sees only its props"));
        assert!(err(reads("{{props.lable}}")).contains("props has no lable"));
        assert!(err(reads("{{item.x}}")).contains("no value for item.x"));
        assert!(err(part(label.clone(), text.clone(), json!({}))).contains("with its example"));
        assert!(
            err(part(label.clone(), text.clone(), json!({ "props": { "label": "{{x}}" } }))).contains("no value for x")
        );
        // Works with its example, but not when only what it requires is given.
        let c = part(
            json!({ "w": { "type": "text" } }),
            json!({ "type": "text", "text": "a", "size": 12, "weight": "{{props.w}}x" }),
            json!({ "props": { "w": "bold" } }),
        );
        assert!(err(c).contains("weight is one of"));
        let c = part(
            json!({ "of": { "type": "node" }, "in": { "type": "number", "default": 4 } }),
            json!({ "type": "vstack", "spacing": "{{props.in}}", "children": ["{{props.of}}"] }),
            json!({ "props": { "of": { "type": "divider" } } }),
        );
        assert!(c.check(&lib).unwrap().is_empty());

        let bad = |name: &str, props: Value| Component::parse(name, "d", &props, &text, &example).unwrap_err();
        assert!(bad("My Tile", json!({})).contains("lowercase"));
        assert!(bad("t", json!({ "a": { "type": "string" } })).contains("unknown type"));
        assert!(bad("t", json!({ "a": { "type": "text", "optional": true } })).contains("unknown field `optional`"));
        assert!(bad("t", json!({ "a": { "type": "choice" } })).contains("options"));
        assert!(bad("t", json!({ "a": { "type": "text", "required": true, "default": "x" } })).contains("not required"));
        assert!(bad("t", json!({ "a": { "type": "number", "default": "x" } })).contains("a number"));
        assert!(Component::parse("t", " ", &json!({}), &text, &example).unwrap_err().contains("description"));
        assert!(Component::parse("t", "d", &json!({}), &Value::Null, &example).unwrap_err().contains("body"));
    }

    #[test]
    fn knows_what_uses_a_component() {
        let use_ = |name: &str| json!({ "type": "component", "name": name });
        let lib = Library::default()
            .with(named("inner", json!({}), json!({ "type": "divider" }), json!({})))
            .with(named("outer", json!({}), json!({ "type": "vstack", "children": [use_("inner")] }), json!({})));
        let l = body(json!({ "type": "vstack", "children": [use_("outer"), use_("stat")] }));
        assert_eq!(uses(&l).into_iter().collect::<Vec<_>>(), ["outer", "stat"]);
        assert!(lib.reaches(uses(&l), "inner") && lib.reaches(uses(&l), "stat"));
        assert!(!lib.reaches(uses(&l), "metric"));
    }
}
