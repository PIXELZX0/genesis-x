//! How the web panel looks: themes, and the `panel` of plugins.
//!
//! A look is CSS and HTML for the whole panel and for single pages. The HTML is a
//! template: `<gx-page>` stands for what it goes around, `<gx-sidebar>` and `<gx-tabbar>`
//! (in the HTML for the whole panel) for the navigation, and a page's HTML without
//! `<gx-page>` takes the page's place. The web panel turns it into elements it knows
//! (web/src/look/template.tsx), so scripts and event handlers in it do nothing.
//!
//! A theme is a look with a name, of which one is on at a time. They are built in, made
//! by the organization, or come from a plugin.
//!
//! A plugin's manifest has them in `panel` (inline, or the path of a JSON file):
//!
//! * `themes`: `{name: {title, description, css, html, pages: {"/agents": {css, html}}}}`,
//!   where `css` and `html` are paths of files in the plugin.
//! * `pages`: `{name: {title, description, icon, html, access, menu, block, height}}`, new
//!   pages at `/p/<plugin>/<name>`. Their files are the plugin's own, with scripts, and
//!   run in a sandboxed frame.
//! * `changes`: a look that is on while the plugin is: how a plugin changes pages.
//!
//! CSS runs in the panel's own page, where a rule such as `input[value^=a] {background:
//! url(https://…)}` would send away what people type. So CSS loads nothing but files of its
//! plugin and `data:` URLs; `clean_css` sees to that.
use crate::plugins::{join, valid_name, Tree};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Largest CSS or HTML file.
const MAX_FILE: usize = 256 << 10;
/// Most CSS and HTML of one theme, or of all of a plugin's.
const MAX_TOTAL: usize = 2 << 20;
const MAX_PAGES: usize = 64;
const MAX_THEMES: usize = 32;
/// Stands for the address of the plugin's files in cleaned CSS.
const FILE_SCHEME: &str = "gx-file:";

/// CSS and HTML, for the whole panel or one page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Files {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// The folder in the plugin that pictures in `html` are relative to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    #[serde(flatten)]
    pub all: Files,
    /// By the page's path: `/agents`, `/agents/:id`, `/chat/*`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pages: BTreeMap<String, Files>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub look: Look,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    Member,
    /// The organization's owners and admins.
    Admin,
}

/// A page a plugin adds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Its HTML file, relative to the plugin's folder.
    pub html: String,
    #[serde(default)]
    pub access: Access,
    /// Whether the navigation lists it.
    pub menu: bool,
    /// Whether people can put it on their dashboard.
    pub block: bool,
    /// Its height there in pixels; without one it is as high as its content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// What a plugin brings to the panel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    #[serde(default)]
    pub themes: BTreeMap<String, Theme>,
    #[serde(default)]
    pub pages: BTreeMap<String, Page>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Look>,
}

/// The themes every organization has. Dark is the panel's own look.
pub const BUILTIN: &[&str] = &["dark", "light", "system", "midnight"];

pub fn builtin(name: &str) -> Option<Look> {
    const LIGHT: &str = include_str!("themes/light.css");
    let css = match name {
        "dark" => None,
        "light" => Some(LIGHT.to_string()),
        "system" => Some(format!("@media (prefers-color-scheme: light) {{\n{LIGHT}}}\n")),
        "midnight" => Some(include_str!("themes/midnight.css").to_string()),
        _ => return None,
    };
    Some(Look { all: Files { css, ..Default::default() }, pages: BTreeMap::new() })
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// A page's path as looks name it.
pub fn page_path(p: &str) -> Result<String, String> {
    let bad = || format!("{p:?} is not a page; use its path, such as /agents, /agents/:id or /chat/*");
    let ok = |b: u8| b.is_ascii_alphanumeric() || b"-_./:*".contains(&b);
    let t = p.trim();
    let t = if t.len() > 1 { t.trim_end_matches('/') } else { t };
    if !t.starts_with('/') || t.len() > 120 || t.contains("//") || !t.bytes().all(ok) {
        return Err(bad());
    }
    match t.find('*') {
        Some(i) if i + 1 != t.len() || !t.ends_with("/*") => Err(bad()),
        _ => Ok(t.into()),
    }
}

/// Reads files of a plugin for its panel, up to a total size.
struct Reader<'a> {
    tree: &'a Tree,
    dir: &'a str,
    total: usize,
}

impl Reader<'_> {
    fn file(&mut self, path: &str) -> Result<&str, String> {
        let t = self.tree.text(&join(self.dir, path)).ok_or_else(|| format!("the file {path} is missing"))?;
        check_size(path, t, &mut self.total)?;
        Ok(t)
    }

    fn files(&mut self, v: &Value) -> Result<Files, String> {
        let mut out = Files::default();
        if let Some(p) = text(v, "css") {
            let p = join("", &p);
            let folder = parent(&p).to_string();
            let (tree, dir) = (self.tree, self.dir);
            let css = self.file(&p)?;
            out.css = Some(
                clean_css(css, &|url| {
                    // What follows the path (`font.eot?#iefix`) changes nothing here.
                    let rel = url.split(['?', '#']).next().unwrap_or("");
                    let path = join(&folder, rel);
                    let plain = !rel.starts_with('/') && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b));
                    if !plain {
                        return Err(format!("loads {url:?}; it can only load files of the plugin (letters, digits, - _ .) and data: URLs"));
                    }
                    if !tree.exists(&join(dir, &path)) {
                        return Err(format!("loads {url:?}, which is not in the plugin"));
                    }
                    Ok(format!("{FILE_SCHEME}{path}"))
                })
                .map_err(|e| format!("{p} {e}"))?,
            );
        }
        if let Some(p) = text(v, "html") {
            let p = join("", &p);
            out.html = Some(self.file(&p)?.to_string());
            out.dir = Some(parent(&p).to_string());
        }
        Ok(out)
    }

    fn look(&mut self, v: &Value) -> Result<Look, String> {
        let mut look = Look { all: self.files(v)?, pages: BTreeMap::new() };
        for (page, f) in v.get("pages").and_then(Value::as_object).into_iter().flatten() {
            look.pages.insert(page_path(page)?, self.files(f)?);
        }
        check_look(&look)?;
        Ok(look)
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn check_size(what: &str, t: &str, total: &mut usize) -> Result<(), String> {
    *total += t.len();
    if t.len() > MAX_FILE {
        return Err(format!("{what} is larger than {} KB", MAX_FILE >> 10));
    }
    if *total > MAX_TOTAL {
        return Err(format!("its CSS and HTML are larger than {} MB together", MAX_TOTAL >> 20));
    }
    Ok(())
}

fn check_look(l: &Look) -> Result<(), String> {
    if l.pages.len() > MAX_PAGES {
        return Err(format!("it changes more than {MAX_PAGES} pages"));
    }
    if l.all.html.as_deref().is_some_and(|h| !h.to_ascii_lowercase().contains("<gx-page")) {
        return Err("the HTML for the whole panel needs a <gx-page></gx-page> where the pages go".into());
    }
    Ok(())
}

impl Panel {
    /// Read `panel` of the manifest of the plugin in `dir`.
    pub fn read(tree: &Tree, dir: &str, v: &Value) -> Result<Panel, String> {
        let o = v.as_object().ok_or("`panel` must be an object")?;
        let mut r = Reader { tree, dir, total: 0 };
        let named = |k: &str| -> Result<Vec<(String, Value)>, String> {
            let Some(o) = o.get(k).and_then(Value::as_object) else { return Ok(Vec::new()) };
            match o.keys().find(|n| !valid_name(n)) {
                Some(n) => Err(format!("{n:?} is not a valid name")),
                None => Ok(o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
            }
        };
        let mut panel = Panel::default();
        for (name, t) in named("themes")? {
            let look = r.look(&t).map_err(|e| format!("the theme {name}: {e}"))?;
            if look == Look::default() {
                return Err(format!("the theme {name} has no css, html or pages"));
            }
            let title = text(&t, "title").unwrap_or_else(|| name.clone());
            panel.themes.insert(name, Theme { title, description: text(&t, "description"), look });
        }
        for (name, p) in named("pages")? {
            let e = |e: String| format!("the page {name}: {e}");
            let html = join("", &text(&p, "html").ok_or_else(|| e("it has no html".into()))?);
            if !tree.exists(&join(dir, &html)) {
                return Err(e(format!("the file {html} is missing")));
            }
            let flag = |k: &str, or: bool| p.get(k).and_then(Value::as_bool).unwrap_or(or);
            let access = match p.get("access") {
                None | Some(Value::Null) => Access::Member,
                Some(a) => {
                    serde_json::from_value(a.clone()).map_err(|_| e(format!("access is member or admin, not {a}")))?
                }
            };
            let page = Page {
                title: text(&p, "title").unwrap_or_else(|| name.clone()),
                description: text(&p, "description"),
                icon: text(&p, "icon"),
                html,
                access,
                menu: flag("menu", true),
                block: flag("block", false),
                height: p.get("height").and_then(Value::as_u64).map(|h| h.clamp(40, 2000) as u32),
            };
            panel.pages.insert(name.clone(), page);
        }
        if panel.themes.len() > MAX_THEMES || panel.pages.len() > MAX_PAGES {
            return Err(format!("it has more than {MAX_THEMES} themes or {MAX_PAGES} pages"));
        }
        if let Some(c) = o.get("changes").filter(|c| !c.is_null()) {
            let look = r.look(c).map_err(|e| format!("`changes`: {e}"))?;
            panel.changes = (look != Look::default()).then_some(look);
        }
        if panel == Panel::default() {
            return Err("`panel` has no themes, pages or changes".into());
        }
        Ok(panel)
    }
}

/// What a plugin brings to the panel, for catalogs and installed-plugin lists.
pub fn summary(p: &Panel) -> Value {
    let titles =
        |t: Vec<(&String, &String)>| t.into_iter().map(|(n, t)| json!({ "name": n, "title": t })).collect::<Vec<_>>();
    let changes = p.changes.as_ref().map(|c| {
        let whole = c.all.css.is_some() || c.all.html.is_some();
        whole.then(|| "*".to_string()).into_iter().chain(c.pages.keys().cloned()).collect::<Vec<_>>()
    });
    json!({
        "themes": titles(p.themes.iter().map(|(n, t)| (n, &t.title)).collect()),
        "pages": titles(p.pages.iter().map(|(n, p)| (n, &p.title)).collect()),
        "changes": changes.unwrap_or_default(),
    })
}

/// Check a theme made in the panel. It has no files of its own to load.
pub fn check_own(look: Look) -> Result<Look, String> {
    let mut total = 0;
    let mut check = |at: &str, f: Files| -> Result<Files, String> {
        let keep = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
        let f = Files { css: keep(f.css), html: keep(f.html), dir: None };
        for (kind, t) in [("CSS", &f.css), ("HTML", &f.html)] {
            check_size(&format!("the {kind} for {at}"), t.as_deref().unwrap_or(""), &mut total)?;
        }
        if let Some(css) = &f.css {
            clean_css(css, &no_files).map_err(|e| format!("the CSS for {at} {e}"))?;
        }
        Ok(f)
    };
    let mut out = Look { all: check("all pages", look.all)?, pages: BTreeMap::new() };
    for (p, f) in look.pages {
        let p = page_path(&p)?;
        let f = check(&p, f)?;
        if f != Files::default() {
            out.pages.insert(p, f);
        }
    }
    check_look(&out)?;
    Ok(out)
}

fn no_files(url: &str) -> Result<String, String> {
    Err(format!("loads {url:?}; it can only load data: URLs"))
}

/// A look as the web panel takes it. `files` is the address of the plugin's files.
pub fn served(look: &Look, files: Option<&str>) -> Value {
    let one = |f: &Files| {
        let css = f.css.as_ref().and_then(|c| match files {
            Some(base) => Some(c.replace(&format!("url(\"{FILE_SCHEME}"), &format!("url(\"{base}"))),
            None => clean_css(c, &no_files).ok(),
        });
        let base = files.zip(f.dir.as_deref()).map(|(b, d)| if d.is_empty() { b.into() } else { format!("{b}{d}/") });
        json!({ "css": css, "html": f.html, "base": base })
    };
    let mut v = one(&look.all);
    v["pages"] = look
        .pages
        .iter()
        .map(|(p, f)| {
            let mut v = one(f);
            v["path"] = json!(p);
            v
        })
        .collect();
    v
}

/// The colours a theme sets, for a picture of it: by the name after `--color-`.
pub fn colors(look: &Look) -> Map<String, Value> {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"--color-(bg|surface|line|ink|fg|fg-2|fg-3|run|ok)\s*:\s*(#[0-9a-fA-F]{3,8}|(?:rgb|hsl|oklch|oklab)a?\([0-9a-z.,%/ -]+\))\s*[;}]").expect("valid")
    });
    let mut out = Map::new();
    for c in RE.captures_iter(look.all.css.as_deref().unwrap_or("")) {
        out.entry(c[1].to_string()).or_insert_with(|| json!(&c[2]));
    }
    out
}

/// Functions whose bare strings are addresses.
const STRING_URLS: &[&str] = &["image-set", "-webkit-image-set", "image", "src"];

/// CSS that loads nothing but what `resolve` allows: `resolve` gets every address that is
/// not a `data:` one or a `#fragment`, and gives the one to use. Reads CSS as browsers do
/// (CSS Syntax 3), escapes included, and refuses what it cannot be sure about.
pub fn clean_css(css: &str, resolve: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
    let css = css
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace(['\r', '\u{c}'], "\n")
        .replace('\0', "\u{fffd}");
    let s = Scan { c: css.chars().collect() };
    let mut out = String::with_capacity(css.len());
    // Open brackets, with whether strings directly in them are addresses.
    let mut open: Vec<(char, bool)> = Vec::new();
    let address = |a: &str| -> Result<String, String> {
        let a = a.trim();
        let kept = a.starts_with('#') || a.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"));
        let a = if kept { a.to_string() } else { resolve(a)? };
        let quoted = a.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\a ");
        Ok(format!("url(\"{quoted}\")"))
    };
    let mut i = 0;
    while i < s.c.len() {
        let urls = open.last().is_some_and(|o| o.1);
        let start = i;
        match s.c[i] {
            '/' if s.at(i + 1) == Some('*') => {
                i += 2;
                while !(s.at(i) == Some('*') && s.at(i + 1) == Some('/')) {
                    if i >= s.c.len() {
                        return Err("has a comment without an end".into());
                    }
                    i += 1;
                }
                i += 2;
            }
            '<' if s.has(i, "<!--") => i += 4,
            q @ ('"' | '\'') => {
                let (t, end) = s.string(i + 1, q)?;
                i = end;
                if urls {
                    out.push_str(&address(&t)?);
                    continue;
                }
            }
            '@' | '#' if s.name_at(i + 1) => {
                let (name, end) = s.name(i + 1);
                if s.c[i] == '@' && name.eq_ignore_ascii_case("import") {
                    return Err("uses @import; put all the CSS in one file".into());
                }
                i = end;
            }
            _ if s.name_at(i) => {
                let (name, end) = s.name(i);
                i = end;
                if s.at(i) == Some('(') {
                    let name = name.to_ascii_lowercase();
                    i += 1;
                    if name == "url" {
                        let (a, end) = s.url(i)?;
                        i = end;
                        out.push_str(&address(&a)?);
                        continue;
                    }
                    if urls && name != "type" {
                        return Err(format!(
                            "uses {name}() inside a function that loads pictures; write the address there"
                        ));
                    }
                    open.push((')', STRING_URLS.contains(&name.as_str())));
                }
            }
            '\\' => return Err("has a \\ that escapes nothing".into()),
            c @ ('(' | '[' | '{') => {
                let end = match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                open.push((end, false));
                i += 1;
            }
            c @ (')' | ']' | '}') => {
                if open.last().is_some_and(|o| o.0 == c) {
                    open.pop();
                }
                i += 1;
            }
            _ => i += 1,
        }
        out.extend(&s.c[start..i.min(s.c.len())]);
    }
    if !open.is_empty() {
        return Err(format!("is missing a closing {}", open[open.len() - 1].0));
    }
    Ok(out)
}

struct Scan {
    c: Vec<char>,
}

impl Scan {
    fn at(&self, i: usize) -> Option<char> {
        self.c.get(i).copied()
    }

    fn has(&self, i: usize, s: &str) -> bool {
        s.chars().enumerate().all(|(k, c)| self.at(i + k) == Some(c))
    }

    fn escape_at(&self, i: usize) -> bool {
        self.at(i) == Some('\\') && self.at(i + 1).is_some_and(|c| c != '\n')
    }

    /// Whether a run of name characters (a name, a number with its unit) starts here.
    fn name_at(&self, i: usize) -> bool {
        self.at(i).is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || !c.is_ascii())
            || self.escape_at(i)
    }

    fn name(&self, mut i: usize) -> (String, usize) {
        let mut out = String::new();
        while self.name_at(i) {
            if self.at(i) == Some('\\') {
                let (c, end) = self.escape(i + 1);
                out.push(c);
                i = end;
            } else {
                out.push(self.c[i]);
                i += 1;
            }
        }
        (out, i)
    }

    /// The character an escape stands for; `i` is after the backslash.
    fn escape(&self, i: usize) -> (char, usize) {
        let hex: String = self.c[i..].iter().take(6).take_while(|c| c.is_ascii_hexdigit()).collect();
        if hex.is_empty() {
            return (self.c[i], i + 1);
        }
        let mut end = i + hex.len();
        if self.at(end).is_some_and(|c| c.is_ascii_whitespace()) {
            end += 1;
        }
        let c = u32::from_str_radix(&hex, 16).ok().filter(|n| *n != 0).and_then(char::from_u32);
        (c.unwrap_or('\u{fffd}'), end)
    }

    /// The text of a string and where it ends; `i` is after its opening quote.
    fn string(&self, mut i: usize, quote: char) -> Result<(String, usize), String> {
        let mut out = String::new();
        loop {
            match self.at(i) {
                None | Some('\n') => return Err("has a string without a closing quote".into()),
                Some(c) if c == quote => return Ok((out, i + 1)),
                Some('\\') => match self.at(i + 1) {
                    None => return Err("has a string without a closing quote".into()),
                    Some('\n') => i += 2,
                    Some(_) => {
                        let (c, end) = self.escape(i + 1);
                        out.push(c);
                        i = end;
                    }
                },
                Some(c) => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }

    /// The address of a `url(…)` and where that ends; `i` is after its `(`.
    fn url(&self, mut i: usize) -> Result<(String, usize), String> {
        let space = |mut i: usize| {
            while self.at(i).is_some_and(|c| c.is_ascii_whitespace()) {
                i += 1;
            }
            i
        };
        i = space(i);
        let mut out = String::new();
        if let Some(q @ ('"' | '\'')) = self.at(i) {
            (out, i) = self.string(i + 1, q)?;
        } else {
            while let Some(c) = self.at(i).filter(|c| *c != ')' && !c.is_ascii_whitespace()) {
                if matches!(c, '"' | '\'' | '(') || c.is_control() {
                    return Err("has a url() that needs quotes around its address".into());
                }
                if c == '\\' {
                    if !self.escape_at(i) {
                        return Err("has a url() that needs quotes around its address".into());
                    }
                    let (c, end) = self.escape(i + 1);
                    out.push(c);
                    i = end;
                } else {
                    out.push(c);
                    i += 1;
                }
            }
        }
        i = space(i);
        match self.at(i) {
            Some(')') => Ok((out, i + 1)),
            _ => Err("has a url() with more than an address in it".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::File;

    fn none(css: &str) -> Result<String, String> {
        clean_css(css, &no_files)
    }

    #[test]
    fn plain_css_is_untouched() {
        for css in [
            ":root { --color-bg: #fff; }\n.a > .b::after { content: \"https://x\"; width: calc(1px + 2%); }",
            "/* url(https://x) */ @media (min-width: 10px) { a[href=\"https://x\"] { color: red } }",
            ".md\\:p { filter: url(\"#blur\"); background: url(\"data:image/png;base64,AA==\") }",
            "@font-face { src: local('x') } .a { color: var(--url) }",
        ] {
            assert_eq!(none(css).as_deref(), Ok(css));
        }
        for t in BUILTIN {
            assert!(check_own(builtin(t).unwrap()).is_ok(), "{t}");
        }
    }

    #[test]
    fn css_loads_nothing_from_elsewhere() {
        for css in [
            "a { background: url(https://x) }",
            "a { background: URL( 'https://x' ) }",
            "a { background: u\\72 l(https://x) }",
            "a { background: \\75\\72\\6c(//x) }",
            "a { background: url(/api/me) }",
            "a { background: url(x.png) }",
            "a { background: image-set(\"https://x\" 1x) }",
            "a { background: -webkit-image-set('//x' 1x) }",
            "a { --x: \"https://x\"; background: image-set(var(--x) 1x) }",
            "a { background: src(var(--x)) }",
            "a { background: image-set(type(\"image/png\") \"https://x\" 1x) }",
            "@import 'https://x';",
            "@\\69mport url(x);",
            "@IMPORT \"x\";",
            "<!--url(https://x)-->",
            "a { background: url(ht\\74ps://x) }",
            "a { --x: url(https://x) }",
            // Hidden from readers that skip comments or strings wrongly.
            "a { b: \"\\\"; c: url(https://x) }",
            "a { b: '\n; background: url(https://x) }",
            "/* a */ b { c: url(https://x) } /* d */",
            "a/*\\*/{ b: url(https://x) }",
            "a { background: url(da\\74 a:x\"y) }",
            "a { ",
        ] {
            assert!(none(css).is_err(), "{css}");
        }
    }

    #[test]
    fn escapes_do_not_get_out_of_an_address() {
        let out = none("a { b: url(\"data:x\\\") ; c: url(https://x)\") }").unwrap();
        assert_eq!(out, "a { b: url(\"data:x\\\") ; c: url(https://x)\") }");
        // Read again it is the same.
        assert_eq!(none(&out).unwrap(), out);
    }

    fn tree(files: &[(&str, &str)]) -> Tree {
        let f = |c: &str| File { data: c.as_bytes().to_vec(), mode: 0o644 };
        Tree { files: files.iter().map(|(p, c)| (p.to_string(), f(c))).collect() }
    }

    #[test]
    fn reads_a_plugins_panel() {
        let t = tree(&[
            ("p/themes/a.css", "body { background: url(img/bg.png) } @font-face { src: url('../f.woff2?v=1#x') }"),
            ("p/themes/img/bg.png", ""),
            ("p/f.woff2", ""),
            ("p/themes/a.html", "<gx-sidebar></gx-sidebar><gx-page></gx-page>"),
            ("p/pages/x.html", "<h1>x</h1>"),
            ("p/agents.html", "<p>hi</p><gx-page></gx-page>"),
        ]);
        let v = json!({
            "themes": { "a": { "title": "A", "css": "./themes/a.css", "html": "themes/a.html", "pages": { "/agents/": { "html": "agents.html" } } } },
            "pages": { "x": { "title": "X", "html": "pages/x.html", "block": true, "height": 9 } },
            "changes": { "pages": { "/agents": { "html": "agents.html" } } },
        });
        let p = Panel::read(&t, "p", &v).unwrap();
        // It is stored as JSON.
        assert_eq!(serde_json::from_value::<Panel>(json!(p)).unwrap(), p);
        let s = served(&p.themes["a"].look, Some("/f/"));
        assert_eq!(
            s["css"],
            "body { background: url(\"/f/themes/img/bg.png\") } @font-face { src: url(\"/f/f.woff2\") }"
        );
        assert_eq!(
            (&s["base"], &s["pages"][0]["path"], &s["pages"][0]["base"]),
            (&json!("/f/themes/"), &json!("/agents"), &json!("/f/"))
        );
        assert_eq!((p.pages["x"].menu, p.pages["x"].height), (true, Some(40)));
        assert_eq!(summary(&p)["changes"], json!(["/agents"]));

        let bad = |v: Value| Panel::read(&t, "p", &v).unwrap_err();
        assert!(bad(json!({ "themes": { "a": { "css": "nope.css" } } })).contains("missing"));
        assert!(bad(json!({ "themes": { "a": { "html": "agents2.html" } } })).contains("missing"));
        assert!(bad(json!({ "changes": { "html": "pages/x.html" } })).contains("gx-page"));
        assert!(bad(json!({ "changes": { "pages": { "agents": {} } } })).contains("not a page"));
        assert!(bad(json!({ "pages": { "a/b": { "html": "pages/x.html" } } })).contains("not a valid name"));
        assert!(bad(json!({})).contains("no themes"));
    }

    #[test]
    fn page_paths() {
        assert_eq!(page_path("/").unwrap(), "/");
        assert_eq!(page_path(" /chat/* ").unwrap(), "/chat/*");
        for p in ["", "agents", "//x", "/a*", "/*/a", "/a b", "/a?b"] {
            assert!(page_path(p).is_err(), "{p}");
        }
    }

    #[test]
    fn own_themes() {
        let files =
            |css: &str, html: &str| Files { css: Some(css.into()), html: Some(html.into()), dir: Some("x".into()) };
        let l = Look { all: files(" ", ""), pages: [("/agents".to_string(), files("a{}", ""))].into() };
        let l = check_own(l).unwrap();
        assert_eq!(
            (l.all, l.pages["/agents"].css.as_deref(), &l.pages["/agents"].dir),
            (Files::default(), Some("a{}"), &None)
        );
        assert!(check_own(Look { all: files("", "<p>"), pages: BTreeMap::new() }).is_err());
        let c = colors(&builtin("light").unwrap());
        assert_eq!(c["bg"], "#ffffff");
    }
}
