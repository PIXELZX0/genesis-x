//! Plugin repositories on GitHub and the plugins in them.
//!
//! A repository lists its plugins in `.genesis-x/marketplace.json`, or in
//! `.claude-plugin/marketplace.json` as Claude Code plugin marketplaces do, so community
//! marketplaces work unchanged. A repository without a marketplace file but with a
//! `plugin.json` or a `skills/` folder at its root is one plugin.
//!
//! A plugin is a folder holding:
//! * `skills/<name>/SKILL.md`: instructions with `name` and `description` front matter,
//!   plus any files they refer to. `commands/<name>.md` files are read as skills too.
//! * `.mcp.json`: MCP servers (`{"mcpServers": {name: {command, args, env} | {type: "http", url, headers}}}`).
//!   `${VAR}` and `${VAR:-default}` placeholders are filled with values set at install;
//!   `${GX_PLUGIN_ROOT}` (or `${CLAUDE_PLUGIN_ROOT}`) is the plugin's folder on the VM.
//! * `.genesis-x/plugin.json` or `.claude-plugin/plugin.json` (optional): name, version,
//!   description, author, and extra `skills`, `commands` or `mcpServers` locations.
//! * `channels` in the manifest (inline, or the path of a JSON file): services people
//!   talk to the agent from, such as Matrix. Each names a bridge, an MCP server
//!   configuration (`command`/`args`/`env` or `url`/`headers`) whose `${VAR}`
//!   placeholders are the channel's settings, asked for when the channel is added. See
//!   `crate::channels::plugin` for the tools a bridge offers.
//! * `hooks/hooks.json` (or `hooks` in the manifest), in Claude Code's format: commands
//!   run on the agent's computer before and after tool calls (`PreToolUse`,
//!   `PostToolUse`). See `crate::runtime::plugin_hooks`.
//! * `api` in the manifest (inline, or the path of a JSON file): an HTTP API the plugin
//!   adds to Genesis X, answered by a server of the plugin. See `crate::plugin_api`.
//!
//! * `panel` in the manifest (inline, or the path of a JSON file): themes, pages and
//!   changes of pages for the web panel. See `crate::looks`.
//!
//! Repositories are downloaded as one tarball from codeload.github.com, so syncing costs
//! no GitHub API calls. Plugins a marketplace takes from another GitHub repository
//! (`github`, `url` and `git-subdir` sources) are fetched from that repository on install.
use crate::{
    looks::{self, Panel},
    plugin_api::{self, Decl},
};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The plugins agent `$1` has, as a table to select from: its own installs, and those of
/// its organization (`agent_id` null) that it has no own copy of. Bind the agent's id first.
pub const AGENT_PLUGINS: &str = "(SELECT DISTINCT ON (p.name) p.* FROM agent_plugins p JOIN agents ag ON ag.id = $1
     WHERE p.agent_id = ag.id OR (p.agent_id IS NULL AND p.org_id = ag.org_id)
     ORDER BY p.name, p.agent_id NULLS LAST)";

/// Largest repository tarball downloaded.
const MAX_DOWNLOAD: usize = 64 << 20;
/// Most bytes kept from one repository once unpacked; larger files are skipped.
const MAX_UNPACKED: usize = 128 << 20;
const MAX_FILE: usize = 8 << 20;
/// Limits for one plugin's bundle.
const MAX_PLUGIN_BYTES: usize = 32 << 20;
const MAX_PLUGIN_FILES: usize = 4000;
const MAX_SKILL_BODY: usize = 200_000;

/// Placeholders that name the plugin's folder on the VM.
pub const ROOT_VARS: &[&str] = &["GX_PLUGIN_ROOT", "CLAUDE_PLUGIN_ROOT"];

/// A GitHub repository, optionally at a branch, tag or commit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    pub owner: String,
    pub repo: String,
    pub git_ref: Option<String>,
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.owner, self.repo)?;
        if let Some(r) = &self.git_ref {
            write!(f, "@{r}")?;
        }
        Ok(())
    }
}

fn valid_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        && s != "."
        && s != ".."
}

fn valid_ref(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.contains("..")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
}

/// Parse `owner/repo`, `owner/repo@ref`, or a github.com URL (`…/owner/repo`,
/// `…/owner/repo.git`, `…/owner/repo/tree/<ref>`).
pub fn parse_source(input: &str) -> Result<Source, String> {
    let s = input.trim();
    let bad = || format!("{s:?} is not a GitHub repository; use owner/repo or https://github.com/owner/repo");
    let (path, mut git_ref) = match s.split_once('@') {
        Some((p, r)) => (p, Some(r.to_string())),
        None => (s, None),
    };
    let path = path
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_start_matches("github.com/")
        .trim_end_matches('/');
    let mut parts = path.split('/');
    let owner = parts.next().unwrap_or("");
    let repo = parts.next().unwrap_or("").trim_end_matches(".git");
    let rest: Vec<&str> = parts.collect();
    match rest.as_slice() {
        [] => {}
        ["tree", r @ ..] if !r.is_empty() && git_ref.is_none() => git_ref = Some(r.join("/")),
        _ => return Err(bad()),
    }
    if !valid_part(owner) || !valid_part(repo) {
        return Err(bad());
    }
    if let Some(r) = &git_ref {
        if !valid_ref(r) {
            return Err(format!("{r:?} is not a valid branch, tag or commit"));
        }
    }
    Ok(Source { owner: owner.into(), repo: repo.into(), git_ref })
}

/// A git URL from a marketplace entry, when it points at GitHub.
fn github_url(url: &str, git_ref: Option<&str>) -> Option<Source> {
    let u = url.trim();
    let u = u.strip_prefix("git@github.com:").map(|r| format!("github.com/{r}")).unwrap_or_else(|| u.to_string());
    if !u.contains("github.com/") {
        return None;
    }
    let mut s = parse_source(&u).ok()?;
    if let Some(r) = git_ref.filter(|r| valid_ref(r)) {
        s.git_ref = Some(r.to_string());
    }
    Some(s)
}

/// A file from a repository.
pub struct File {
    pub data: Vec<u8>,
    pub mode: u32,
}

/// A repository's files by path, relative to its root.
#[derive(Default)]
pub struct Tree {
    pub files: BTreeMap<String, File>,
}

impl Tree {
    pub fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).and_then(|f| std::str::from_utf8(&f.data).ok())
    }

    fn json(&self, path: &str) -> Result<Option<Value>, String> {
        match self.text(path) {
            None => Ok(None),
            Some(t) => serde_json::from_str(t).map(Some).map_err(|e| format!("{path} is not valid JSON: {e}")),
        }
    }

    pub fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// Whether any file sits under `dir`.
    fn has_dir(&self, dir: &str) -> bool {
        let p = format!("{dir}/");
        self.files.range(p.clone()..).next().is_some_and(|(k, _)| k.starts_with(&p))
    }

    /// Files under `dir` ("" for the root), with paths relative to it.
    fn under<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = (&'a str, &'a File)> + 'a {
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let len = prefix.len();
        self.files
            .range(prefix.clone()..)
            .take_while(move |(k, _)| k.starts_with(&prefix))
            .map(move |(k, f)| (&k[len..], f))
    }

    /// Unpack a GitHub tarball, dropping its top-level folder.
    pub fn from_tar_gz(bytes: &[u8]) -> Result<Tree, String> {
        let mut ar = tar::Archive::new(GzDecoder::new(bytes));
        let mut tree = Tree::default();
        let mut total = 0usize;
        for entry in ar.entries().map_err(|e| format!("bad archive: {e}"))? {
            let mut entry = entry.map_err(|e| format!("bad archive: {e}"))?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let path = entry.path().map_err(|e| format!("bad archive: {e}"))?.to_string_lossy().into_owned();
            let Some((_, rel)) = path.split_once('/') else { continue };
            if rel.is_empty() || rel.split('/').any(|c| c == ".." || c == ".git") {
                continue;
            }
            let size = entry.size() as usize;
            if size > MAX_FILE || total + size > MAX_UNPACKED {
                continue;
            }
            let mode = entry.header().mode().unwrap_or(0o644);
            let mut data = Vec::with_capacity(size);
            entry.read_to_end(&mut data).map_err(|e| format!("bad archive: {e}"))?;
            total += data.len();
            tree.files.insert(rel.to_string(), File { data, mode });
        }
        Ok(tree)
    }
}

/// How long a download is reused, so installing on several agents in a row downloads once.
const CACHE_FOR: Duration = Duration::from_secs(120);

/// Download a repository's files. Unless `fresh`, a download from the last two minutes
/// is reused.
pub async fn download(src: &Source, fresh: bool) -> Result<Arc<Tree>, String> {
    static CACHE: Mutex<Vec<(Source, Instant, Arc<Tree>)>> = Mutex::new(Vec::new());
    if !fresh {
        let mut c = CACHE.lock().expect("lock");
        c.retain(|(_, at, _)| at.elapsed() < CACHE_FOR);
        if let Some((_, _, t)) = c.iter().find(|(s, _, _)| s == src) {
            return Ok(t.clone());
        }
    }
    let tree = Arc::new(fetch_tree(src).await?);
    let mut c = CACHE.lock().expect("lock");
    c.retain(|(s, _, _)| s != src);
    // Keep at most two repositories in memory.
    if c.len() >= 2 {
        c.remove(0);
    }
    c.push((src.clone(), Instant::now(), tree.clone()));
    Ok(tree)
}

async fn fetch_tree(src: &Source) -> Result<Tree, String> {
    let url = format!(
        "https://codeload.github.com/{}/{}/tar.gz/{}",
        src.owner,
        src.repo,
        src.git_ref.as_deref().unwrap_or("HEAD")
    );
    let resp = reqwest::Client::new()
        .get(&url)
        .header("user-agent", concat!("genesis-x/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| format!("cannot reach GitHub: {e}"))?;
    match resp.status().as_u16() {
        200 => {}
        404 => {
            return Err(match &src.git_ref {
                Some(r) => format!("{}/{} has no branch, tag or commit {r:?}, or it is private", src.owner, src.repo),
                None => format!(
                    "GitHub repository {}/{} not found (private repositories are not supported)",
                    src.owner, src.repo
                ),
            })
        }
        s => return Err(format!("GitHub returned HTTP {s} for {src}")),
    }
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download of {src} failed: {e}"))?;
        if body.len() + chunk.len() > MAX_DOWNLOAD {
            return Err(format!("{src} is larger than {} MB", MAX_DOWNLOAD >> 20));
        }
        body.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || Tree::from_tar_gz(&body)).await.map_err(|e| e.to_string())?
}

/// Where a marketplace entry's files are.
#[derive(Debug, Clone, PartialEq)]
pub enum Location {
    /// A folder of the marketplace repository ("" for its root).
    Here(String),
    /// A folder of another GitHub repository.
    GitHub(Source, String),
    /// A source this server cannot fetch.
    Unsupported(String),
}

/// One plugin as a marketplace lists it.
#[derive(Debug, Clone)]
pub struct Listing {
    pub name: String,
    pub location: Location,
    /// The marketplace entry, which may also carry the manifest (`strict: false`).
    pub entry: Value,
}

pub struct Marketplace {
    pub name: String,
    pub description: String,
    pub plugins: Vec<Listing>,
}

pub const MARKETPLACE_FILES: &[&str] = &[".genesis-x/marketplace.json", ".claude-plugin/marketplace.json"];
const MANIFEST_FILES: &[&str] = &[".genesis-x/plugin.json", ".claude-plugin/plugin.json"];

pub fn join(dir: &str, rel: &str) -> String {
    let rel = rel.trim().trim_start_matches("./").trim_end_matches('/');
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn str_field<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn location(source: &Value, plugin_root: Option<&str>) -> Location {
    match source {
        Value::String(s) => {
            let s = s.trim();
            if s.starts_with("./") || s.starts_with("../") || s == "." || plugin_root.is_none() {
                Location::Here(join("", s))
            } else {
                Location::Here(join(plugin_root.unwrap_or(""), s))
            }
        }
        Value::Object(o) => {
            let kind = o.get("source").and_then(Value::as_str).unwrap_or("");
            let git_ref = o.get("sha").or(o.get("ref")).and_then(Value::as_str);
            let path = o.get("path").and_then(Value::as_str).map(|p| join("", p)).unwrap_or_default();
            let found = match kind {
                "github" => o.get("repo").and_then(Value::as_str).and_then(|r| {
                    let mut s = parse_source(r).ok()?;
                    if let Some(g) = git_ref.filter(|g| valid_ref(g)) {
                        s.git_ref = Some(g.to_string());
                    }
                    Some(s)
                }),
                "url" | "git" | "git-subdir" => {
                    o.get("url").and_then(Value::as_str).and_then(|u| github_url(u, git_ref))
                }
                other => return Location::Unsupported(format!("{other} sources are not supported")),
            };
            match found {
                Some(s) => Location::GitHub(s, path),
                None => Location::Unsupported("only plugins hosted on GitHub can be installed".into()),
            }
        }
        _ => Location::Unsupported("the marketplace entry has no source".into()),
    }
}

/// A valid plugin, skill or server name.
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        && !s.starts_with('.')
}

/// Read a repository's plugin list.
pub fn marketplace(tree: &Tree, src: &Source) -> Result<Marketplace, String> {
    for file in MARKETPLACE_FILES {
        let Some(m) = tree.json(file)? else { continue };
        let root = m.pointer("/metadata/pluginRoot").and_then(Value::as_str).map(|r| join("", r));
        let mut plugins = Vec::new();
        for p in m.get("plugins").and_then(Value::as_array).cloned().unwrap_or_default() {
            let Some(name) = str_field(&p, "name").map(String::from) else { continue };
            let location = if valid_name(&name) {
                location(p.get("source").unwrap_or(&Value::Null), root.as_deref())
            } else {
                Location::Unsupported(format!("{name:?} is not a valid plugin name"))
            };
            plugins.push(Listing { name, location, entry: p });
        }
        return Ok(Marketplace {
            name: str_field(&m, "name").unwrap_or(&src.repo).to_string(),
            description: str_field(&m, "description")
                .or_else(|| m.pointer("/metadata/description").and_then(Value::as_str))
                .unwrap_or("")
                .to_string(),
            plugins,
        });
    }
    // A repository that is itself one plugin.
    let manifest = MANIFEST_FILES.iter().find_map(|f| tree.json(f).ok().flatten());
    if manifest.is_some() || tree.has_dir("skills") || tree.exists(".mcp.json") || tree.exists(HOOK_FILE) {
        let m = manifest.unwrap_or_else(|| json!({}));
        let name = str_field(&m, "name").unwrap_or(&src.repo).to_string();
        return Ok(Marketplace {
            name: name.clone(),
            description: str_field(&m, "description").unwrap_or("").to_string(),
            plugins: vec![Listing { name, location: Location::Here(String::new()), entry: m }],
        });
    }
    Err(format!(
        "{src} is not a plugin repository: it has no {} and no plugin at its root",
        MARKETPLACE_FILES.join(" or ")
    ))
}

/// Front matter of a Markdown file (a small YAML subset: `key: value`, quoted values,
/// values continued on indented lines, and `|` / `>` blocks), and the body after it.
pub fn front_matter(text: &str) -> (HashMap<String, String>, &str) {
    let mut out = HashMap::new();
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = t.strip_prefix("---").filter(|r| r.starts_with('\n') || r.starts_with("\r\n")) else {
        return (out, t);
    };
    let Some(end) = rest.find("\n---") else { return (out, t) };
    let head = &rest[..end];
    let after = &rest[end + 4..];
    let body = after.split_once('\n').map(|(_, b)| b).unwrap_or("");
    let lines: Vec<&str> = head.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if line.starts_with(char::is_whitespace) || line.trim_start().starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let key = k.trim().to_string();
        let v = v.trim();
        let mut cont = Vec::new();
        while i < lines.len() && (lines[i].starts_with(char::is_whitespace) || lines[i].trim().is_empty()) {
            cont.push(lines[i]);
            i += 1;
        }
        let value = if v.starts_with('|') || v.starts_with('>') {
            let indent =
                cont.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            let block: Vec<&str> =
                cont.iter().map(|l| if l.len() >= indent { &l[indent..] } else { l.trim() }).collect();
            if v.starts_with('|') {
                block.join("\n").trim_end().to_string()
            } else {
                block.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
            }
        } else {
            let mut all = vec![v];
            all.extend(cont.iter().map(|l| l.trim()).filter(|l| !l.is_empty()));
            let joined = all.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            unquote(&joined)
        };
        out.insert(key, value);
    }
    (out, body)
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        serde_json::from_str::<String>(s).unwrap_or_else(|_| s[1..s.len() - 1].to_string())
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].replace("''", "'")
    } else {
        s.to_string()
    }
}

/// First prose line of a Markdown body, for skills without a description.
fn first_line(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("```"))
        .unwrap_or("")
        .chars()
        .take(300)
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// The skill's folder (or command file), relative to the plugin root.
    pub path: String,
    /// Instructions without front matter.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Var {
    pub name: String,
    pub required: bool,
}

/// A plugin read from its files.
pub struct Plugin {
    pub name: String,
    pub version: Option<String>,
    pub description: String,
    pub author: Option<String>,
    pub homepage: Option<String>,
    pub category: Option<String>,
    pub skills: Vec<Skill>,
    /// MCP server configurations by name.
    pub mcp: Map<String, Value>,
    /// Channel declarations by name: a bridge server configuration plus `title`,
    /// `description`, `fields`, `open` and `allowed_hint`.
    pub channels: Map<String, Value>,
    /// Command hooks on tool calls.
    pub hooks: Vec<HookDef>,
    /// Model providers by name, checked (`gx_llm::CustomApi`).
    pub providers: Map<String, Value>,
    /// An HTTP API it adds.
    pub api: Option<Decl>,
    /// Themes, pages and page changes for the web panel.
    pub panel: Option<Panel>,
    pub vars: Vec<Var>,
    pub files: usize,
    pub size: usize,
    pub digest: String,
    /// tar.gz of the plugin's folder.
    pub bundle: Vec<u8>,
}

/// Events plugin hooks may handle. Others in a hooks file are ignored.
pub const HOOK_EVENTS: &[&str] = &["PreToolUse", "PostToolUse"];
const HOOK_FILE: &str = "hooks/hooks.json";
const MAX_HOOKS: usize = 32;
const MAX_PROVIDERS: usize = 32;

/// One command hook of a plugin, from Claude Code's hooks format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookDef {
    pub event: String,
    /// A regular expression the whole tool name must match; none matches every tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    /// Run with bash on the agent's computer; the event comes as JSON on stdin.
    pub command: String,
    /// Seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
}

/// The regular expression of a hook matcher, which must match the whole tool name.
pub fn hook_matcher(m: &str) -> Result<regex::Regex, String> {
    regex::Regex::new(&format!("^(?:{m})$"))
        .map_err(|e| format!("the hook matcher {m:?} is not a valid regular expression: {e}"))
}

/// Command hooks from a hooks file: `{"hooks": {"PreToolUse": [{"matcher", "hooks":
/// [{"type": "command", "command", "timeout"}]}]}}`, or the event map itself. Hooks of
/// other types and events are left out.
fn hook_defs(v: &Value) -> Result<Vec<HookDef>, String> {
    let events = v.get("hooks").and_then(Value::as_object).or(v.as_object());
    let mut out = Vec::new();
    for event in HOOK_EVENTS {
        let Some(groups) = events.and_then(|e| e.get(*event)) else { continue };
        for g in groups.as_array().into_iter().flatten() {
            let matcher = str_field(g, "matcher").filter(|m| *m != "*").map(String::from);
            if let Some(m) = &matcher {
                hook_matcher(m)?;
            }
            for h in g.get("hooks").and_then(Value::as_array).into_iter().flatten() {
                if str_field(h, "type").unwrap_or("command") != "command" {
                    continue;
                }
                let Some(command) = str_field(h, "command") else { continue };
                out.push(HookDef {
                    event: event.to_string(),
                    matcher: matcher.clone(),
                    command: command.to_string(),
                    timeout: h.get("timeout").and_then(Value::as_u64),
                });
            }
        }
    }
    Ok(out)
}

fn paths(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => Vec::new(),
    }
}

fn author(v: &Value) -> Option<String> {
    match v.get("author") {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().into()),
        Some(Value::Object(o)) => {
            o.get("name").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        }
        _ => None,
    }
}

/// `${NAME}` and `${NAME:-default}` placeholders in a string.
fn placeholders(s: &str, out: &mut BTreeMap<String, bool>) {
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        let after = &rest[i + 2..];
        let Some(end) = after.find('}') else { break };
        let inner = &after[..end];
        let (name, has_default) = match inner.split_once(":-") {
            Some((n, _)) => (n, true),
            None => (inner, false),
        };
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !ROOT_VARS.contains(&name)
        {
            let required = out.entry(name.to_string()).or_insert(false);
            *required |= !has_default;
        }
        rest = &after[end + 1..];
    }
}

fn walk_strings(v: &Value, f: &mut impl FnMut(&str)) {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().for_each(|x| walk_strings(x, f)),
        Value::Object(o) => o.values().for_each(|x| walk_strings(x, f)),
        _ => {}
    }
}

/// Fill placeholders: install-time values, then the default after `:-`, else "".
/// `root` replaces the plugin-folder placeholders when known.
pub fn expand(s: &str, vars: &HashMap<String, String>, root: Option<&str>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let inner = &after[..end];
        let (name, default) = match inner.split_once(":-") {
            Some((n, d)) => (n, Some(d)),
            None => (inner, None),
        };
        if ROOT_VARS.contains(&name) {
            match root {
                Some(r) => out.push_str(r),
                None => out.push_str(&rest[i..i + 3 + end]),
            }
        } else if let Some(v) = vars.get(name).filter(|v| !v.is_empty()) {
            out.push_str(v);
        } else {
            out.push_str(default.unwrap_or(""));
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// MCP servers from a `.mcp.json`-style value: `{"mcpServers": {...}}` or the map itself.
fn mcp_servers(v: &Value) -> Map<String, Value> {
    let map = v.get("mcpServers").and_then(Value::as_object).or_else(|| v.as_object()).cloned().unwrap_or_default();
    map.into_iter()
        .filter(|(name, c)| valid_name(name) && (c.get("command").is_some() || c.get("url").is_some()))
        .collect()
}

/// Channel declarations with a usable bridge (stdio or http).
fn channel_configs(o: &Map<String, Value>) -> Map<String, Value> {
    o.iter()
        .filter(|(name, c)| {
            valid_name(name)
                && c.is_object()
                && (c.get("command").is_some() || c.get("url").is_some())
                && matches!(transport(c), "stdio" | "http")
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// The keys of a channel declaration that configure its bridge server.
const BRIDGE_KEYS: &[&str] = &["command", "args", "env", "url", "headers"];

/// The settings a channel asks for when it is added: the `${VAR}` placeholders of its
/// bridge, described by its `fields` (`label`, `secret`, `placeholder`, `help`), an
/// object by name or an array of objects with `name`. An array keeps its order;
/// otherwise settings that are not secret come first.
pub fn channel_fields(c: &Value) -> Vec<Value> {
    let mut found = BTreeMap::new();
    for k in BRIDGE_KEYS {
        if let Some(v) = c.get(*k) {
            walk_strings(v, &mut |s| placeholders(s, &mut found));
        }
    }
    let described: Vec<(String, Value)> = match c.get("fields") {
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(Value::Array(a)) => {
            a.iter().filter_map(|f| Some((str_field(f, "name")?.to_string(), f.clone()))).collect()
        }
        _ => Vec::new(),
    };
    let ordered = matches!(c.get("fields"), Some(Value::Array(_)));
    let mut names: Vec<String> = described.iter().map(|(k, _)| k.clone()).filter(|k| found.contains_key(k)).collect();
    names.extend(found.keys().filter(|k| !names.contains(k)).cloned().collect::<Vec<_>>());
    let mut out: Vec<Value> = names
        .into_iter()
        .map(|name| {
            let d = described.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone()).unwrap_or_else(|| json!({}));
            let upper = name.to_uppercase();
            let guess = ["TOKEN", "SECRET", "PASSWORD", "KEY"].iter().any(|w| upper.contains(w));
            json!({
                "name": name,
                "label": str_field(&d, "label").unwrap_or(&name),
                "required": found[&name],
                "secret": d.get("secret").and_then(Value::as_bool).unwrap_or(guess),
                "placeholder": str_field(&d, "placeholder"),
                "help": str_field(&d, "help"),
            })
        })
        .collect();
    if !ordered {
        // Stable: among equals, described fields keep coming first.
        out.sort_by_key(|f| f["secret"].as_bool() == Some(true));
    }
    out
}

/// A channel as catalogs and installed-plugin lists show it.
pub fn channel_summary(channels: &Map<String, Value>) -> Vec<Value> {
    channels
        .iter()
        .map(|(n, c)| json!({ "name": n, "title": str_field(c, "title").unwrap_or(n), "transport": transport(c) }))
        .collect()
}

/// Model providers from a manifest's `providers`: an object by name.
fn provider_decls(o: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for (name, v) in o {
        if !valid_name(name) {
            return Err(format!("{name:?} is not a valid provider name"));
        }
        let api = gx_llm::CustomApi::parse(v).map_err(|e| format!("the provider {name}: {e}"))?;
        out.insert(name.clone(), json!(api));
    }
    if out.len() > MAX_PROVIDERS {
        return Err(format!("the plugin has more than {MAX_PROVIDERS} providers"));
    }
    Ok(out)
}

/// A stored provider declaration, ready to call.
pub fn provider_api(plugin: &str, name: &str, decl: &Value) -> Result<gx_llm::CustomApi, String> {
    let mut api = gx_llm::CustomApi::parse(decl).map_err(|e| format!("the provider {name} of {plugin}: {e}"))?;
    api.id = format!("{plugin}:{name}");
    Ok(api)
}

/// A provider as catalogs and installed-plugin lists show it.
pub fn provider_summary(providers: &Map<String, Value>) -> Vec<Value> {
    providers.iter().map(|(n, p)| json!({ "name": n, "title": str_field(p, "title").unwrap_or(n) })).collect()
}

/// The transport a server configuration uses: stdio, http, or an unsupported one.
pub fn transport(c: &Value) -> &str {
    if c.get("command").is_some() {
        return "stdio";
    }
    match c.get("type").or(c.get("transport")).and_then(Value::as_str) {
        None | Some("http") | Some("streamable-http") | Some("streamableHttp") => "http",
        Some(other) => other,
    }
}

/// Read the plugin in `dir` of `tree`. `entry` is its marketplace entry, if any.
pub fn read_plugin(tree: &Tree, dir: &str, entry: &Value) -> Result<Plugin, String> {
    let at = |rel: &str| join(dir, rel);
    let manifest =
        MANIFEST_FILES.iter().find_map(|f| tree.json(&at(f)).transpose()).transpose()?.unwrap_or_else(|| json!({}));
    let field = |k: &str| str_field(&manifest, k).or_else(|| str_field(entry, k)).map(String::from);
    let name = field("name").ok_or("the plugin has no name")?;
    if !valid_name(&name) {
        return Err(format!("{name:?} is not a valid plugin name"));
    }

    // Skills: skills/<name>/SKILL.md, a SKILL.md directly in a listed folder, and commands/*.md.
    let mut skills: Vec<Skill> = Vec::new();
    let mut skill_dirs = vec!["skills".to_string()];
    skill_dirs.extend(paths(manifest.get("skills")).into_iter().chain(paths(entry.get("skills"))));
    let mut seen_dirs = std::collections::HashSet::new();
    let add = |skills: &mut Vec<Skill>, path: String, text: &str, fallback: &str| {
        let (fm, body) = front_matter(text);
        let name = fm
            .get("name")
            .map(|s| s.trim().to_string())
            .filter(|n| valid_name(n))
            .unwrap_or_else(|| fallback.to_string());
        if !valid_name(&name) || skills.iter().any(|s| s.name == name) {
            return;
        }
        let description =
            fm.get("description").cloned().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| first_line(body));
        let body: String = body.trim().chars().take(MAX_SKILL_BODY).collect();
        skills.push(Skill { name, description: description.trim().to_string(), path, body });
    };
    for d in skill_dirs {
        let d = join("", &d);
        if !seen_dirs.insert(d.clone()) {
            continue;
        }
        let full = at(&d);
        if let Some(text) = tree.text(&format!("{full}/SKILL.md")) {
            let fallback = d.rsplit('/').next().unwrap_or(&name).to_string();
            add(&mut skills, d.clone(), text, &fallback);
            continue;
        }
        let children: Vec<String> = tree
            .under(&full)
            .filter_map(|(rel, _)| rel.strip_suffix("/SKILL.md").filter(|s| !s.contains('/')).map(String::from))
            .collect();
        for child in children {
            if let Some(text) = tree.text(&format!("{full}/{child}/SKILL.md")) {
                add(&mut skills, join(&d, &child), text, &child);
            }
        }
    }
    let mut command_dirs = vec!["commands".to_string()];
    command_dirs.extend(paths(manifest.get("commands")).into_iter().chain(paths(entry.get("commands"))));
    for d in command_dirs {
        let d = join("", &d);
        if d.ends_with(".md") {
            if let Some(text) = tree.text(&at(&d)) {
                let stem = d.rsplit('/').next().unwrap_or("").trim_end_matches(".md").to_string();
                add(&mut skills, d.clone(), text, &stem);
            }
            continue;
        }
        let files: Vec<String> = tree
            .under(&at(&d))
            .filter_map(|(rel, _)| rel.strip_suffix(".md").filter(|s| !s.contains('/')).map(String::from))
            .collect();
        for stem in files {
            if let Some(text) = tree.text(&at(&format!("{d}/{stem}.md"))) {
                add(&mut skills, join(&d, &format!("{stem}.md")), text, &stem);
            }
        }
    }

    // MCP servers: the manifest's mcpServers (inline or a file), else .mcp.json.
    let declared = manifest.get("mcpServers").or(entry.get("mcpServers"));
    let mcp = match declared {
        Some(Value::Object(_)) => mcp_servers(declared.unwrap_or(&Value::Null)),
        Some(Value::String(p)) => tree.json(&at(p))?.map(|v| mcp_servers(&v)).unwrap_or_default(),
        _ => tree.json(&at(".mcp.json"))?.map(|v| mcp_servers(&v)).unwrap_or_default(),
    };
    let declared = manifest.get("channels").or(entry.get("channels"));
    let channels = match declared {
        Some(Value::Object(o)) => channel_configs(o),
        Some(Value::String(p)) => tree
            .json(&at(p))?
            .map(|v| {
                channel_configs(v.get("channels").and_then(Value::as_object).or(v.as_object()).unwrap_or(&Map::new()))
            })
            .unwrap_or_default(),
        _ => Map::new(),
    };
    let declared = manifest.get("providers").or(entry.get("providers"));
    let providers = match declared {
        Some(Value::Object(o)) => provider_decls(o)?,
        Some(Value::String(p)) => {
            let v = tree.json(&at(p))?.ok_or_else(|| format!("the providers file {p} is missing"))?;
            let o = v.get("providers").and_then(Value::as_object).or(v.as_object());
            provider_decls(o.ok_or_else(|| format!("{p} is not a JSON object"))?)?
        }
        _ => Map::new(),
    };
    let api = match manifest.get("api").or(entry.get("api")) {
        None | Some(Value::Null) => None,
        Some(Value::String(p)) => {
            let v = tree.json(&at(p))?.ok_or_else(|| format!("the API file {p} is missing"))?;
            Some(Decl::parse(v.get("api").unwrap_or(&v)).map_err(|e| format!("{p}: {e}"))?)
        }
        Some(v) => Some(Decl::parse(v)?),
    };
    let panel = match manifest.get("panel").or(entry.get("panel")) {
        None | Some(Value::Null) => None,
        Some(Value::String(p)) => {
            let v = tree.json(&at(p))?.ok_or_else(|| format!("the panel file {p} is missing"))?;
            Some(Panel::read(tree, dir, v.get("panel").unwrap_or(&v)).map_err(|e| format!("{p}: {e}"))?)
        }
        Some(v) => Some(Panel::read(tree, dir, v)?),
    };
    // Hooks: hooks/hooks.json, and the manifest's `hooks` (inline, or files).
    let mut hooks = Vec::new();
    let declared = manifest.get("hooks").or(entry.get("hooks"));
    let mut files = vec![HOOK_FILE.to_string()];
    match declared {
        Some(v @ Value::Object(_)) => hooks.extend(hook_defs(v)?),
        other => files.extend(paths(other).into_iter().map(|p| join("", &p)).filter(|p| p != HOOK_FILE)),
    }
    for f in files {
        if let Some(v) = tree.json(&at(&f))? {
            hooks.extend(hook_defs(&v)?);
        }
    }
    if hooks.len() > MAX_HOOKS {
        return Err(format!("the plugin has more than {MAX_HOOKS} hooks"));
    }

    // Settings come from the configurations of its MCP servers and its API's. Hook commands are run by bash, which
    // reads `${NAME}` from the environment itself, so they add none.
    let mut found = BTreeMap::new();
    walk_strings(&Value::Object(mcp.clone()), &mut |s| placeholders(s, &mut found));
    if let Some(a) = &api {
        walk_strings(&json!(a.server), &mut |s| placeholders(s, &mut found));
    }
    let vars = found.into_iter().map(|(name, required)| Var { name, required }).collect();

    let (bundle, files, size, digest) = bundle(tree, dir)?;
    Ok(Plugin {
        version: field("version"),
        description: field("description").unwrap_or_default(),
        author: author(&manifest).or_else(|| author(entry)),
        homepage: field("homepage").or_else(|| field("repository")),
        category: field("category"),
        name,
        skills,
        mcp,
        channels,
        hooks,
        providers,
        api,
        panel,
        vars,
        files,
        size,
        digest,
        bundle,
    })
}

/// tar.gz of a plugin's folder, its file count and size, and a digest of its contents.
fn bundle(tree: &Tree, dir: &str) -> Result<(Vec<u8>, usize, usize, String), String> {
    let mut b = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut hash = Sha256::new();
    let (mut files, mut size) = (0usize, 0usize);
    for (rel, f) in tree.under(dir) {
        files += 1;
        size += f.data.len();
        if files > MAX_PLUGIN_FILES || size > MAX_PLUGIN_BYTES {
            return Err(format!(
                "the plugin is too large (more than {MAX_PLUGIN_FILES} files or {} MB)",
                MAX_PLUGIN_BYTES >> 20
            ));
        }
        let exec = f.mode & 0o111 != 0;
        let mut h = tar::Header::new_gnu();
        h.set_size(f.data.len() as u64);
        h.set_mode(if exec { 0o755 } else { 0o644 });
        h.set_mtime(0);
        h.set_entry_type(tar::EntryType::Regular);
        b.append_data(&mut h, rel, f.data.as_slice()).map_err(|e| format!("cannot bundle {rel}: {e}"))?;
        hash.update(rel.as_bytes());
        hash.update([0, exec as u8]);
        hash.update(Sha256::digest(&f.data));
    }
    if files == 0 {
        return Err("the plugin folder is empty or missing".into());
    }
    let bytes = b.into_inner().and_then(|g| g.finish()).map_err(|e| e.to_string())?;
    Ok((bytes, files, size, hex::encode(&hash.finalize()[..16])))
}

/// The files of a plugin's bundle, by path.
pub fn unbundle(bundle: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let bad = |e: std::io::Error| format!("bad plugin bundle: {e}");
    let mut ar = tar::Archive::new(GzDecoder::new(bundle));
    let mut out = BTreeMap::new();
    for entry in ar.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let path = entry.path().map_err(bad)?.to_string_lossy().into_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(bad)?;
        out.insert(path, data);
    }
    Ok(out)
}

/// What a plugin offers, for catalogs and installed-plugin lists.
pub fn summary(p: &Plugin) -> Value {
    json!({
        "name": p.name,
        "version": p.version,
        "description": p.description,
        "author": p.author,
        "homepage": p.homepage,
        "category": p.category,
        "skills": p.skills.iter().map(|s| json!({ "name": s.name, "description": s.description })).collect::<Vec<_>>(),
        "mcp": mcp_summary(&p.mcp),
        "channels": channel_summary(&p.channels),
        "hooks": hook_summary(&p.hooks),
        "providers": provider_summary(&p.providers),
        "api": p.api.as_ref().map(plugin_api::summary),
        "panel": p.panel.as_ref().map(looks::summary),
        "vars": p.vars,
        "files": p.files,
        "size": p.size,
        "digest": p.digest,
    })
}

pub fn hook_summary(hooks: &[HookDef]) -> Vec<Value> {
    hooks.iter().map(|h| json!({ "event": h.event, "matcher": h.matcher })).collect()
}

pub fn mcp_summary(mcp: &Map<String, Value>) -> Vec<Value> {
    mcp.iter().map(|(n, c)| json!({ "name": n, "transport": transport(c) })).collect()
}

/// A marketplace entry that could not be read, or is fetched only on install.
fn listing_summary(l: &Listing) -> Value {
    let e = &l.entry;
    json!({
        "name": l.name,
        "version": str_field(e, "version"),
        "description": str_field(e, "description").unwrap_or(""),
        "author": author(e),
        "homepage": str_field(e, "homepage"),
        "category": str_field(e, "category"),
        "skills": [], "mcp": [], "channels": [], "hooks": [], "providers": [], "api": null, "panel": null, "vars": [],
    })
}

/// A repository's catalog: one summary per plugin. Plugins from other repositories are
/// described by their marketplace entry; their contents are read on install.
pub fn catalog(tree: &Tree, m: &Marketplace) -> Vec<Value> {
    m.plugins
        .iter()
        .map(|l| match &l.location {
            Location::Here(dir) => match read_plugin(tree, dir, &l.entry) {
                Ok(p) => {
                    let mut v = summary(&p);
                    // The marketplace entry may describe the plugin better than its manifest.
                    for k in ["description", "category", "homepage"] {
                        if v[k].as_str().is_none_or(str::is_empty) {
                            if let Some(s) = str_field(&l.entry, k) {
                                v[k] = json!(s);
                            }
                        }
                    }
                    v["name"] = json!(l.name);
                    v
                }
                Err(e) => {
                    let mut v = listing_summary(l);
                    v["error"] = json!(e);
                    v
                }
            },
            Location::GitHub(src, path) => {
                let mut v = listing_summary(l);
                v["external"] = json!(if path.is_empty() { src.to_string() } else { format!("{src} · {path}") });
                v
            }
            Location::Unsupported(why) => {
                let mut v = listing_summary(l);
                v["error"] = json!(why);
                v
            }
        })
        .collect()
}

/// Fetch one plugin of a marketplace, following it to another repository when needed.
pub async fn fetch_plugin(tree: &Tree, m: &Marketplace, name: &str) -> Result<Plugin, String> {
    let l =
        m.plugins.iter().find(|l| l.name == name).ok_or_else(|| format!("the repository has no plugin {name:?}"))?;
    let mut p = match &l.location {
        Location::Here(dir) => read_plugin(tree, dir, &l.entry)?,
        Location::GitHub(src, dir) => {
            let other = download(src, false).await?;
            read_plugin(&other, dir, &l.entry)?
        }
        Location::Unsupported(why) => return Err(why.clone()),
    };
    // The marketplace's name is the one people install by.
    p.name = l.name.clone();
    if p.description.is_empty() {
        p.description = str_field(&l.entry, "description").unwrap_or("").to_string();
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> Tree {
        Tree {
            files: files
                .iter()
                .map(|(p, c)| (p.to_string(), File { data: c.as_bytes().to_vec(), mode: 0o644 }))
                .collect(),
        }
    }

    fn src() -> Source {
        parse_source("acme/plugins").unwrap()
    }

    #[test]
    fn parses_sources() {
        let s = parse_source("PIXELZX0/genesis-x-plugins").unwrap();
        assert_eq!((s.owner.as_str(), s.repo.as_str(), s.git_ref), ("PIXELZX0", "genesis-x-plugins", None));
        assert_eq!(parse_source("https://github.com/a/b.git").unwrap().to_string(), "a/b");
        assert_eq!(parse_source("github.com/a/b/tree/feature/x").unwrap().to_string(), "a/b@feature/x");
        assert_eq!(parse_source("a/b@v1.2").unwrap().git_ref.as_deref(), Some("v1.2"));
        assert!(parse_source("a").is_err());
        assert!(parse_source("a/b/c").is_err());
        assert!(parse_source("a/b@../x").is_err());
        assert!(parse_source("https://gitlab.com/a/b").is_err());
        assert_eq!(
            github_url("https://github.com/42Crunch-AI/claude-plugins.git", Some("faf53")).unwrap().to_string(),
            "42Crunch-AI/claude-plugins@faf53"
        );
        assert!(github_url("https://gitlab.com/a/b.git", None).is_none());
    }

    #[test]
    fn reads_front_matter() {
        let (fm, body) = front_matter("---\nname: pdf\ndescription:\n  \"Fill forms,\n  merge files\"\nother: |\n  a\n  b\nmeta:\n  k: v\n---\n# Title\nBody");
        assert_eq!(fm["name"], "pdf");
        assert_eq!(fm["description"], "Fill forms, merge files");
        assert_eq!(fm["other"], "a\nb");
        assert_eq!(body, "# Title\nBody");
        let (fm, body) = front_matter("No front matter");
        assert!(fm.is_empty());
        assert_eq!(body, "No front matter");
        let (fm, _) = front_matter("---\ndescription: >\n  folded\n  text\nname: 'it''s'\n---\n");
        assert_eq!(fm["description"], "folded text");
        assert_eq!(fm["name"], "it's");
    }

    #[test]
    fn reads_marketplaces() {
        let t = tree(&[
            (
                ".claude-plugin/marketplace.json",
                r#"{"name":"m","metadata":{"description":"d","pluginRoot":"./plugins"},"plugins":[
                    {"name":"a","source":"a","description":"from entry"},
                    {"name":"b","source":"./other/b"},
                    {"name":"c","source":{"source":"github","repo":"x/y"}},
                    {"name":"d","source":{"source":"git-subdir","url":"https://github.com/x/z.git","path":"p/d","sha":"abc"}},
                    {"name":"e","source":{"source":"npm","package":"e"}}
                ]}"#,
            ),
            ("plugins/a/skills/s1/SKILL.md", "---\nname: s1\ndescription: first\n---\nDo it"),
            (
                "other/b/.mcp.json",
                r#"{"srv":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/x.js"],"env":{"K":"${KEY}","P":"${PORT:-1}"}}}"#,
            ),
        ]);
        let m = marketplace(&t, &src()).unwrap();
        assert_eq!((m.name.as_str(), m.description.as_str()), ("m", "d"));
        let locs: Vec<_> = m.plugins.iter().map(|p| p.location.clone()).collect();
        assert_eq!(locs[0], Location::Here("plugins/a".into()));
        assert_eq!(locs[1], Location::Here("other/b".into()));
        assert_eq!(locs[2], Location::GitHub(parse_source("x/y").unwrap(), String::new()));
        assert_eq!(locs[3], Location::GitHub(parse_source("x/z@abc").unwrap(), "p/d".into()));
        assert!(matches!(locs[4], Location::Unsupported(_)));

        let cat = catalog(&t, &m);
        assert_eq!(cat[0]["description"], "from entry");
        assert_eq!(cat[0]["skills"][0]["name"], "s1");
        assert_eq!(cat[1]["mcp"][0], json!({ "name": "srv", "transport": "stdio" }));
        assert_eq!(cat[1]["vars"], json!([{ "name": "KEY", "required": true }, { "name": "PORT", "required": false }]));
        assert!(cat[2]["external"].is_string());
        assert!(cat[4]["error"].is_string());
    }

    #[test]
    fn reads_a_single_plugin_repository() {
        let t = tree(&[
            (".genesis-x/plugin.json", r#"{"name":"solo","version":"1.0.0","author":{"name":"Ann"}}"#),
            ("commands/review.md", "---\ndescription: Review a change\n---\nReview it."),
            ("commands/plain.md", "# Plain\n\nNo front matter here."),
            ("skills/x/SKILL.md", "---\nname: x\n---\nSkill body first line.\n"),
            ("skills/x/scripts/run.sh", "echo hi"),
        ]);
        let m = marketplace(&t, &src()).unwrap();
        let p = read_plugin(&t, "", &m.plugins[0].entry).unwrap();
        assert_eq!((p.name.as_str(), p.version.as_deref(), p.author.as_deref()), ("solo", Some("1.0.0"), Some("Ann")));
        let names: Vec<_> =
            p.skills.iter().map(|s| (s.name.as_str(), s.description.as_str(), s.path.as_str())).collect();
        assert_eq!(
            names,
            vec![
                ("x", "Skill body first line.", "skills/x"),
                ("plain", "No front matter here.", "commands/plain.md"),
                ("review", "Review a change", "commands/review.md")
            ]
        );
        assert_eq!(p.files, 5);
        // The bundle unpacks to the plugin's files.
        let back = {
            let mut ar = tar::Archive::new(GzDecoder::new(p.bundle.as_slice()));
            ar.entries().unwrap().map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>()
        };
        assert!(back.contains(&"skills/x/scripts/run.sh".to_string()));
        // Same files, same digest.
        assert_eq!(read_plugin(&t, "", &json!({})).unwrap().digest, p.digest);
    }

    #[test]
    fn reads_providers() {
        let read = |manifest: &str, file: &str| {
            let t = tree(&[(".genesis-x/plugin.json", manifest), ("llm.json", file)]);
            read_plugin(&t, "", &json!({}))
        };
        let p = read(
            r#"{"name":"acme","providers":{"cloud":{"title":"Acme","base_url":"https://api.acme.ai/v1/","headers":{"X-Key":"${API_KEY}"}}}}"#,
            "{}",
        )
        .unwrap();
        assert_eq!(p.providers["cloud"]["base_url"], "https://api.acme.ai/v1");
        assert_eq!(provider_summary(&p.providers), [json!({ "name": "cloud", "title": "Acme" })]);
        // The key belongs to the provider, not to the plugin's settings.
        assert!(p.vars.is_empty());
        let p = read(r#"{"name":"acme","providers":"./llm.json"}"#, r#"{"providers":{"a":{},"b":{"api":"gemini"}}}"#);
        assert_eq!(p.unwrap().providers.len(), 2);
        let e = read(r#"{"name":"acme","providers":{"cloud":{"base_url":"acme"}}}"#, "{}").err().unwrap();
        assert!(e.contains("cloud") && e.contains("base_url"), "{e}");
        assert!(read(r#"{"name":"acme","providers":"nope.json"}"#, "{}").is_err());
    }

    #[test]
    fn reads_hooks() {
        let t = tree(&[
            (".genesis-x/plugin.json", r#"{"name":"ctx","hooks":"./extra/hooks.json"}"#),
            (
                "hooks/hooks.json",
                r#"{"description":"x","hooks":{
                    "PreToolUse":[{"matcher":"Bash|read_file","hooks":[{"type":"command","command":"node ${CLAUDE_PLUGIN_ROOT}/pre.mjs","timeout":5}]}],
                    "PostToolUse":[{"matcher":"*","hooks":[{"command":"python3 post.py ${HOME}"},{"type":"prompt","prompt":"no"}]}],
                    "SessionStart":[{"hooks":[{"type":"command","command":"x"}]}]
                }}"#,
            ),
            ("extra/hooks.json", r#"{"PostToolUse":[{"hooks":[{"type":"command","command":"two"}]}]}"#),
        ]);
        let m = marketplace(&t, &src()).unwrap();
        let p = read_plugin(&t, "", &m.plugins[0].entry).unwrap();
        let got: Vec<_> =
            p.hooks.iter().map(|h| (h.event.as_str(), h.matcher.as_deref(), h.command.as_str(), h.timeout)).collect();
        assert_eq!(
            got,
            vec![
                ("PreToolUse", Some("Bash|read_file"), "node ${CLAUDE_PLUGIN_ROOT}/pre.mjs", Some(5)),
                ("PostToolUse", None, "python3 post.py ${HOME}", None),
                ("PostToolUse", None, "two", None),
            ]
        );
        // `${HOME}` in a hook command is bash's, not a setting.
        assert!(p.vars.is_empty());
        let bad = tree(&[
            (".genesis-x/plugin.json", r#"{"name":"bad"}"#),
            ("hooks/hooks.json", r#"{"hooks":{"PreToolUse":[{"matcher":"(","hooks":[{"command":"x"}]}]}}"#),
        ]);
        let m = marketplace(&bad, &src()).unwrap();
        assert!(read_plugin(&bad, "", &m.plugins[0].entry).err().unwrap().contains("matcher"));
    }

    #[test]
    fn reads_an_api() {
        let read = |m: &str, f: &str| {
            let t = tree(&[(".genesis-x/plugin.json", m), ("api.json", f)]);
            read_plugin(&t, "", &json!({}))
        };
        let api = r#"{"title":"CRM","command":"python3","args":["${GX_PLUGIN_ROOT}/api.py"],"env":{"DB":"${CRM_DB}"},"routes":["GET /contacts"]}"#;
        let p = read(&format!(r#"{{"name":"crm","api":{api}}}"#), "{}").unwrap();
        // Its server's placeholders are settings of the plugin.
        assert_eq!(p.vars.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["CRM_DB"]);
        assert_eq!(summary(&p)["api"]["routes"][0]["path"], "/contacts");
        assert!(read(r#"{"name":"crm","api":"./api.json"}"#, api).unwrap().api.is_some());
        assert!(read(r#"{"name":"crm","api":"./nope.json"}"#, api).is_err());
        assert!(read(r#"{"name":"crm","api":{"command":"x"}}"#, "{}").err().unwrap().contains("routes"));
        assert!(read(r#"{"name":"crm"}"#, "{}").unwrap().api.is_none());
    }

    #[test]
    fn reads_channels() {
        let t = tree(&[(
            ".genesis-x/plugin.json",
            r#"{"name":"matrix","channels":{
                "matrix":{"title":"Matrix","command":"python3","args":["${GX_PLUGIN_ROOT}/bridge.py"],
                    "env":{"HS":"${MATRIX_HOMESERVER}","T":"${MATRIX_ACCESS_TOKEN}","N":"${NAME:-bot}"},
                    "fields":{"MATRIX_HOMESERVER":{"label":"Homeserver","secret":false},"UNUSED":{}}},
                "nobridge":{"title":"x"},
                "Bad Name":{"command":"x"}
            }}"#,
        )]);
        let m = marketplace(&t, &src()).unwrap();
        let p = read_plugin(&t, "", &m.plugins[0].entry).unwrap();
        assert_eq!(p.channels.keys().collect::<Vec<_>>(), ["matrix"]);
        // Channel settings are asked for per channel, not at install.
        assert!(p.vars.is_empty());
        let f = channel_fields(&p.channels["matrix"]);
        let names: Vec<_> = f.iter().map(|f| f["name"].as_str().unwrap()).collect();
        // Settings that are not secret come first.
        assert_eq!(names, ["MATRIX_HOMESERVER", "NAME", "MATRIX_ACCESS_TOKEN"]);
        assert_eq!(f[0]["label"], "Homeserver");
        assert_eq!((f[0]["secret"].as_bool(), f[2]["secret"].as_bool()), (Some(false), Some(true)));
        assert_eq!((f[2]["required"].as_bool(), f[1]["required"].as_bool()), (Some(true), Some(false)));
        assert_eq!(summary(&p)["channels"], json!([{ "name": "matrix", "title": "Matrix", "transport": "stdio" }]));
        // An array keeps its order, secret or not.
        let c = json!({ "command": "x", "env": { "A": "${A_TOKEN}", "B": "${B_URL}" },
            "fields": [{ "name": "A_TOKEN" }, { "name": "B_URL" }] });
        let names: Vec<_> = channel_fields(&c).into_iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["A_TOKEN", "B_URL"]);
        let c = json!({ "command": "x", "env": { "A": "${A_TOKEN}", "B": "${B_URL}" } });
        let names: Vec<_> = channel_fields(&c).into_iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["B_URL", "A_TOKEN"]);
    }

    #[test]
    fn rejects_non_plugin_repositories() {
        assert!(marketplace(&tree(&[("README.md", "hi")]), &src()).is_err());
    }

    #[test]
    fn expands_placeholders() {
        let vars = HashMap::from([("TOKEN".to_string(), "t0k".to_string())]);
        assert_eq!(expand("Bearer ${TOKEN}", &vars, None), "Bearer t0k");
        assert_eq!(expand("${PORT:-8080}/${MISSING}", &vars, None), "8080/");
        assert_eq!(expand("${CLAUDE_PLUGIN_ROOT}/s.js", &vars, Some("/home/a/p")), "/home/a/p/s.js");
        assert_eq!(expand("${GX_PLUGIN_ROOT}/s.js", &vars, None), "${GX_PLUGIN_ROOT}/s.js");
        assert_eq!(expand("open ${ ", &vars, None), "open ${ ");
    }
}
