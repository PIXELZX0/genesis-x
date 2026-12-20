//! Plugin hooks: commands an installed plugin runs on the agent's computer before and
//! after tool calls, in Claude Code's hooks format (`hooks/hooks.json`).
//!
//! A hook gets the event as JSON on stdin (`hook_event_name`, `session_id`, `tool_name`,
//! `tool_input`, `tool_use_id`, and for `PostToolUse` `tool_response`) and answers like a
//! Claude Code hook:
//!
//! * exit 0 with nothing, or text that is not JSON: carry on.
//! * exit 0 with a JSON object on stdout:
//!   - `PreToolUse`: `hookSpecificOutput.permissionDecision` `"deny"` (or `"ask"`, which a
//!     plugin cannot ask of a person, so it is refused too) with
//!     `permissionDecisionReason`; the older `decision: "block"` with `reason`;
//!     `hookSpecificOutput.updatedInput` replaces the tool's input (the policy then
//!     checks the call again); `continue: false` refuses the call with `stopReason`.
//!   - `PostToolUse`: `hookSpecificOutput.updatedToolOutput` (or Claude Code's
//!     `updatedMCPToolOutput`) replaces what the model sees; `decision: "block"` adds
//!     `reason` to the result.
//!   - Both: `hookSpecificOutput.additionalContext` is added to the result.
//! * exit 2: `PreToolUse` refuses the call with stderr as the reason; `PostToolUse` adds
//!   stderr to the result.
//! * any other exit, a timeout or a failure to start: the hook is skipped (logged), so a
//!   broken plugin never stops the agent.
//!
//! Matchers are regular expressions the whole tool name must match. Claude Code's tool
//! names match too (`Bash`, `Read`, `Write`, `Edit`, `Glob`, `Grep`, `Skill`, `Task`),
//! and an `mcp` call matches `mcp__<server>__<tool>`; the input is Genesis X's own.
use super::plugins::PluginSet;
use crate::{
    plugins::{hook_matcher, HookDef},
    state::AppState,
    vmops,
};
use base64::Engine;
use gx_proto::vm::VmRequest;
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};

pub const PRE: &str = "PreToolUse";
pub const POST: &str = "PostToolUse";
const DEFAULT_TIMEOUT: u64 = 30;
const MAX_TIMEOUT: u64 = 120;
/// Largest payload passed inside the command (base64); larger ones go in a file first.
const INLINE_PAYLOAD: usize = 64 * 1024;
/// Tool output sent to a hook is cut to this many bytes.
const MAX_OUTPUT: usize = 256 * 1024;
/// What is kept of a hook's stdout and stderr (the VM returns at most 30 KB of text).
const MAX_STDOUT: usize = 16 * 1024;
const MAX_STDERR: usize = 4 * 1024;

/// What the before-tool hooks decided.
pub enum Pre {
    Run { input: Option<Value>, notes: Vec<String> },
    Deny(String),
}

/// What the after-tool hooks made of the result.
#[derive(Default)]
pub struct Post {
    pub output: Option<String>,
    pub notes: Vec<String>,
}

/// Who and where, for the hook payload.
pub struct Call<'a> {
    pub session: uuid::Uuid,
    pub agent: (uuid::Uuid, &'a str),
    pub id: &'a str,
    pub tool: &'a str,
    pub input: &'a Value,
}

impl PluginSet {
    pub fn has_hooks(&self, event: &str) -> bool {
        self.list.iter().any(|p| p.hooks.iter().any(|h| h.event == event))
    }

    /// The hooks for `event` that match the tool, as (plugin index, hook), in plugin order.
    fn matching(&self, event: &str, tool: &str, input: &Value) -> Vec<(usize, &HookDef)> {
        let names = tool_names(tool, input);
        let mut out = Vec::new();
        for (i, p) in self.list.iter().enumerate() {
            for h in p.hooks.iter().filter(|h| h.event == event) {
                let hit = match &h.matcher {
                    None => true,
                    Some(m) => hook_matcher(m).map(|re| names.iter().any(|n| re.is_match(n))).unwrap_or(false),
                };
                if hit {
                    out.push((i, h));
                }
            }
        }
        out
    }
}

/// The names a matcher is tried against: the tool's own, Claude Code's for it, and for an
/// `mcp` call `mcp__<server>__<tool>`.
fn tool_names(tool: &str, input: &Value) -> Vec<String> {
    let mut names = vec![tool.to_string()];
    let alias = match tool {
        "bash" => Some("Bash"),
        "read_file" => Some("Read"),
        "write_file" => Some("Write"),
        "edit_file" => Some("Edit"),
        "glob" => Some("Glob"),
        "grep" => Some("Grep"),
        "skill" => Some("Skill"),
        "delegate_task" => Some("Task"),
        _ => None,
    };
    names.extend(alias.map(String::from));
    if tool == "mcp" {
        let mut w = input.get("command").and_then(Value::as_str).unwrap_or("").split_whitespace();
        let mut verb = w.next();
        if verb == Some("mcp") {
            verb = w.next();
        }
        if verb == Some("call") {
            if let (Some(server), Some(t)) = (w.next(), w.next()) {
                names.push(format!("mcp__{server}__{t}"));
            }
        }
    }
    names
}

fn payload(event: &str, c: &Call, vm: &vmops::Vm) -> Value {
    json!({
        "hook_event_name": event,
        "session_id": c.session,
        "agent": { "id": c.agent.0, "name": c.agent.1 },
        "computer": vm.name,
        "tool_name": c.tool,
        "tool_input": c.input,
        "tool_use_id": c.id,
    })
}

/// Run the before-tool hooks. Each sees the input as the hooks before it left it; the
/// first that refuses decides.
pub async fn pre_tool(st: &AppState, plugins: &PluginSet, vm: &vmops::Vm, c: &Call<'_>) -> Pre {
    let hooks = plugins.matching(PRE, c.tool, c.input);
    let mut input: Option<Value> = None;
    let mut notes = Vec::new();
    for (idx, h) in hooks {
        let current = input.as_ref().unwrap_or(c.input);
        let call = Call { input: current, ..*c };
        let plugin = &plugins.list[idx].name;
        let Some(ran) = run_logged(st, plugins, vm, idx, h, &payload(PRE, &call, vm)).await else { continue };
        if ran.code == 2 {
            return Pre::Deny(refusal(plugin, ran.stderr.trim()));
        }
        if ran.code != 0 {
            tracing::warn!(
                plugin,
                command = h.command,
                code = ran.code,
                "PreToolUse hook failed: {}",
                ran.stderr.trim()
            );
            continue;
        }
        let Some(v) = json_reply(&ran.stdout) else { continue };
        let hso = v.get("hookSpecificOutput").cloned().unwrap_or(Value::Null);
        if v.get("continue").and_then(Value::as_bool) == Some(false) {
            return Pre::Deny(refusal(plugin, text(&v["stopReason"])));
        }
        let decision = hso
            .get("permissionDecision")
            .and_then(Value::as_str)
            .or_else(|| v.get("decision").and_then(Value::as_str).map(|d| if d == "block" { "deny" } else { d }));
        if matches!(decision, Some("deny") | Some("ask")) {
            let why = hso.get("permissionDecisionReason").or(v.get("reason")).map(text).unwrap_or("");
            return Pre::Deny(refusal(plugin, why));
        }
        if let Some(new) = hso.get("updatedInput").filter(|u| u.is_object()) {
            input = Some(new.clone());
        }
        if let Some(note) = hso.get("additionalContext").map(text).filter(|s| !s.trim().is_empty()) {
            notes.push(note_of(plugin, note));
        }
    }
    Pre::Run { input, notes }
}

/// Run the after-tool hooks on a finished call's text. Each sees the output as the hooks
/// before it left it.
pub async fn post_tool(
    st: &AppState,
    plugins: &PluginSet,
    vm: &vmops::Vm,
    c: &Call<'_>,
    output: &str,
    is_error: bool,
) -> Post {
    let mut post = Post::default();
    for (idx, h) in plugins.matching(POST, c.tool, c.input) {
        let current = post.output.as_deref().unwrap_or(output);
        let mut p = payload(POST, c, vm);
        p["tool_response"] = json!({ "output": cut(current, MAX_OUTPUT), "is_error": is_error });
        let plugin = &plugins.list[idx].name;
        let Some(ran) = run_logged(st, plugins, vm, idx, h, &p).await else { continue };
        if ran.code == 2 {
            if !ran.stderr.trim().is_empty() {
                post.notes.push(note_of(plugin, ran.stderr.trim()));
            }
            continue;
        }
        if ran.code != 0 {
            tracing::warn!(
                plugin,
                command = h.command,
                code = ran.code,
                "PostToolUse hook failed: {}",
                ran.stderr.trim()
            );
            continue;
        }
        let Some(v) = json_reply(&ran.stdout) else { continue };
        let hso = v.get("hookSpecificOutput").cloned().unwrap_or(Value::Null);
        if let Some(new) = hso.get("updatedToolOutput").or(hso.get("updatedMCPToolOutput")).and_then(output_text) {
            post.output = Some(new);
        }
        if v.get("decision").and_then(Value::as_str) == Some("block") {
            if let Some(r) = v.get("reason").map(text).filter(|s| !s.trim().is_empty()) {
                post.notes.push(note_of(plugin, r));
            }
        }
        if let Some(note) = hso.get("additionalContext").map(text).filter(|s| !s.trim().is_empty()) {
            post.notes.push(note_of(plugin, note));
        }
    }
    post
}

fn refusal(plugin: &str, why: &str) -> String {
    if why.trim().is_empty() {
        format!("refused by a hook of the {plugin} plugin")
    } else {
        format!("refused by a hook of the {plugin} plugin: {}", why.trim())
    }
}

fn note_of(plugin: &str, note: &str) -> String {
    format!("[{plugin} hook] {}", note.trim())
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// A replacement output: a string, MCP content blocks, or an object with `content`.
fn output_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(blocks) => {
            let t: Vec<&str> = blocks.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect();
            (!t.is_empty()).then(|| t.join("\n"))
        }
        Value::Object(o) => o.get("content").and_then(output_text).or_else(|| o.get("text").and_then(output_text)),
        _ => None,
    }
}

fn json_reply(stdout: &str) -> Option<Value> {
    let t = stdout.trim();
    t.starts_with('{').then(|| serde_json::from_str::<Value>(t).ok()).flatten().filter(Value::is_object)
}

fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

async fn run_logged(
    st: &AppState,
    plugins: &PluginSet,
    vm: &vmops::Vm,
    idx: usize,
    h: &HookDef,
    payload: &Value,
) -> Option<Ran> {
    match run(st, plugins, vm, idx, h, payload).await {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::warn!(plugin = plugins.list[idx].name, command = h.command, "{} hook did not run: {e}", h.event);
            None
        }
    }
}

/// Run one hook on `vm` with `payload` on stdin.
async fn run(
    st: &AppState,
    plugins: &PluginSet,
    vm: &vmops::Vm,
    idx: usize,
    h: &HookDef,
    payload: &Value,
) -> Result<Ran, String> {
    let root = plugins.root(st, vm, idx).await?;
    let p = &plugins.list[idx];
    let timeout = h.timeout.unwrap_or(DEFAULT_TIMEOUT).clamp(1, MAX_TIMEOUT);
    let body = payload.to_string();
    let b64 = base64::engine::general_purpose::STANDARD.encode(body.as_bytes());
    let input = if b64.len() <= INLINE_PAYLOAD {
        inline_input(&b64)
    } else {
        let file = format!(".genesis-x/hooks/{}.json", uuid::Uuid::new_v4());
        let w =
            vmops::call(st, vm, VmRequest::WriteFile { path: file.clone(), content: body }, Duration::from_secs(60))
                .await?;
        if w.is_error {
            return Err(format!("cannot write the hook input: {}", w.text));
        }
        format!("mv \"$HOME/{file}\" \"$d/in\"\n")
    };
    let mut env: HashMap<String, String> =
        p.env.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.clone())).collect();
    env.insert("CLAUDE_PLUGIN_ROOT".into(), root.clone());
    env.insert("GX_PLUGIN_ROOT".into(), root);
    let req = VmRequest::Exec { command: script(&h.command, &input), cwd: None, timeout_ms: Some(timeout * 1000), env };
    let out = vmops::call(st, vm, req, Duration::from_secs(timeout + 30)).await?;
    parse_ran(&out.text).ok_or_else(|| {
        if out.is_error {
            out.text.chars().take(300).collect()
        } else {
            format!("unexpected output: {}", out.text.chars().take(300).collect::<String>())
        }
    })
}

/// Shell lines that put the base64 payload in `$d/in`.
fn inline_input(b64: &str) -> String {
    let lines: Vec<&str> =
        b64.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).expect("base64 is ASCII")).collect();
    format!("base64 -d > \"$d/in\" <<'GX_HOOK_EOF'\n{}\nGX_HOOK_EOF\n", lines.join("\n"))
}

/// The bash script that runs a hook command with `$d/in` (set up by `input`) on stdin
/// and prints its exit code, stdout and stderr for `parse_ran`.
fn script(command: &str, input: &str) -> String {
    format!(
        r#"d=$(mktemp -d) || exit 0
trap 'rm -rf "$d"' EXIT
{input}export CLAUDE_PROJECT_DIR="${{CLAUDE_PROJECT_DIR:-$HOME}}"
( {command}
) < "$d/in" > "$d/out" 2> "$d/err"
rc=$?
printf 'GX_HOOK %s\n' "$rc"
head -c {MAX_STDOUT} "$d/out" | base64 | tr -d '\n'; echo
head -c {MAX_STDERR} "$d/err" | base64 | tr -d '\n'; echo
"#
    )
}

fn parse_ran(text: &str) -> Option<Ran> {
    let mut lines = text.lines().skip_while(|l| !l.starts_with("GX_HOOK "));
    let code = lines.next()?.strip_prefix("GX_HOOK ")?.trim().parse().ok()?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut part = || {
        let l = lines.next().unwrap_or("").trim();
        String::from_utf8_lossy(&b64.decode(l).unwrap_or_default()).into_owned()
    };
    let stdout = part();
    let stderr = part();
    Some(Ran { code, stdout, stderr })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::plugins::Installed;

    fn set(hooks: Vec<HookDef>) -> PluginSet {
        PluginSet::of(vec![Installed {
            id: uuid::Uuid::new_v4(),
            name: "ctx".into(),
            digest: "d".into(),
            skills: Vec::new(),
            mcp: Default::default(),
            hooks,
            env: HashMap::new(),
        }])
    }

    fn hook(event: &str, matcher: Option<&str>) -> HookDef {
        HookDef { event: event.into(), matcher: matcher.map(String::from), command: "x".into(), timeout: None }
    }

    #[test]
    fn matches_tool_names_and_aliases() {
        let s = set(vec![
            hook(PRE, Some("Bash|Read")),
            hook(PRE, Some("read")),
            hook(POST, None),
            hook(PRE, Some("mcp__github:github__.*")),
        ]);
        let n = |tool: &str, input: Value| s.matching(PRE, tool, &input).len();
        assert_eq!(n("bash", json!({})), 1);
        assert_eq!(n("read_file", json!({})), 1);
        // Matchers match whole names.
        assert_eq!(n("read_email", json!({})), 0);
        assert_eq!(n("mcp", json!({ "command": "call github:github create_issue" })), 1);
        assert_eq!(n("mcp", json!({ "command": "list github:github" })), 0);
        assert_eq!(s.matching(POST, "memory", &json!({})).len(), 1);
        assert!(s.has_hooks(POST) && !set(vec![]).has_hooks(PRE));
    }

    #[test]
    fn reads_hook_runs() {
        let b = base64::engine::general_purpose::STANDARD;
        let text = format!("noise\nGX_HOOK 2\n{}\n{}\n", b.encode("{}"), b.encode("no big reads"));
        let r = parse_ran(&text).unwrap();
        assert_eq!((r.code, r.stdout.as_str(), r.stderr.as_str()), (2, "{}", "no big reads"));
        let r = parse_ran("GX_HOOK 0\n\n\n").unwrap();
        assert_eq!((r.code, r.stdout.as_str()), (0, ""));
        assert!(parse_ran("command timed out").is_none());
    }

    #[test]
    fn runs_a_hook_script() {
        let payload = json!({ "tool_name": "bash", "tool_input": { "command": "echo 'quoted' \"$HOME\"" }, "x": "한".repeat(200) });
        let b64 = base64::engine::general_purpose::STANDARD.encode(payload.to_string());
        let sh = script(
            "python3 -c 'import json,sys; e=json.load(sys.stdin); print(json.dumps({\"tool\": e[\"tool_name\"]})); print(\"to stderr\", file=sys.stderr); sys.exit(2)'",
            &inline_input(&b64),
        );
        let out = std::process::Command::new("bash").arg("-c").arg(&sh).output().unwrap();
        let r = parse_ran(&String::from_utf8_lossy(&out.stdout)).unwrap();
        assert_eq!(r.code, 2);
        assert_eq!(json_reply(&r.stdout).unwrap()["tool"], "bash");
        assert_eq!(r.stderr.trim(), "to stderr");
        // A command ending in a comment still runs to the end of the script.
        let out = std::process::Command::new("bash")
            .arg("-c")
            .arg(script("cat # comment", &inline_input(&b64)))
            .output()
            .unwrap();
        let r = parse_ran(&String::from_utf8_lossy(&out.stdout)).unwrap();
        assert_eq!((r.code, serde_json::from_str::<Value>(&r.stdout).unwrap()), (0, payload));
    }

    #[test]
    fn reads_replacement_output() {
        assert_eq!(output_text(&json!("short")).as_deref(), Some("short"));
        assert_eq!(
            output_text(&json!([{ "type": "text", "text": "a" }, { "type": "text", "text": "b" }])).as_deref(),
            Some("a\nb")
        );
        assert_eq!(output_text(&json!({ "content": [{ "type": "text", "text": "c" }] })).as_deref(), Some("c"));
        assert_eq!(output_text(&json!(3)), None);
        assert!(json_reply("not json").is_none());
        assert!(json_reply(" {\"a\":1}\n").is_some());
        assert_eq!(cut("한국어", 4), "한");
    }
}
