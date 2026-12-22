//! Scripts: one `script` call runs Python the model wrote, which calls the agent's other
//! tools, works through what they return and prints what the model should see. Only that
//! output enters the context.
//!
//! The script runs on the agent's computer (`script_runner.py`), but its tool calls run
//! here, like any other call: policy, hooks, vault masking and the log all apply. The two
//! sides talk through files in a folder on the computer, with the operations every computer
//! already has (`Exec`, `WriteFile`), so nodes and computers need no update.
//!
//! A toolkit is a set of tools an agent made: Python functions in a skill's
//! ```` ```python toolkit ```` block. It lives in the skill library, with its drafts,
//! review and per-agent choice, and scripts import it.
use crate::{state::AppState, vmops};
use futures::{future::BoxFuture, stream::FuturesUnordered, StreamExt};
use gx_llm::ToolSpec;
use gx_proto::vm::{VmOutput, VmRequest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};
use uuid::Uuid;

pub const TOOL: &str = "script";
/// What opens a toolkit in a skill's body; a line of three backticks closes it.
pub const FENCE: &str = "```python toolkit";

const RUNNER: &str = include_str!("script_runner.py");
const MAX_CODE: usize = 100_000;
const DEFAULT_TIMEOUT_MS: u64 = 300_000;
/// The longest a computer lets a command run.
const MAX_TIMEOUT_MS: u64 = 600_000;
/// Tool calls one script may make, and how many run at a time.
const MAX_CALLS: usize = 1_000;
const PARALLEL: usize = 8;
/// Bytes of a reply in one message: computers refuse requests over 2 MB.
const REPLY_PART: usize = 1_000_000;

/// Tools a script cannot call: they ask or show the person something under their own call
/// in the chat, or manage this conversation.
const DIRECT_ONLY: &[&str] = &[
    TOOL,
    "delegate_task",
    "send_file",
    super::plan::TOOL,
    super::squeeze::TOOL,
    super::artifacts::TOOL,
    super::widgets::TOOL,
    super::message::TOOL,
    super::human::SECRET,
    super::human::TAKEOVER,
    super::question::TOOL,
];

pub fn callable(tool: &str) -> bool {
    !DIRECT_ONLY.contains(&tool)
}

#[derive(Debug, PartialEq)]
pub struct Script {
    pub code: String,
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    pub timeout_ms: u64,
}

pub fn parse(args: &Value) -> Result<Script, String> {
    let code = args["code"].as_str().unwrap_or("").to_string();
    if code.trim().is_empty() {
        return Err("code is required: the Python script to run".into());
    }
    if code.len() > MAX_CODE {
        return Err(format!("a script is at most {} KB", MAX_CODE / 1000));
    }
    let names = |k: &str| -> Result<Vec<String>, String> {
        if args[k].is_null() {
            return Ok(Vec::new());
        }
        serde_json::from_value(args[k].clone()).map_err(|_| format!("{k} is a list of names"))
    };
    let timeout_ms = args["timeout_ms"].as_u64().unwrap_or(DEFAULT_TIMEOUT_MS).clamp(1_000, MAX_TIMEOUT_MS);
    Ok(Script { code, tools: names("tools")?, skills: names("skills")?, timeout_ms })
}

/// The code of the toolkit in a skill's body, if it has one.
pub fn toolkit(body: &str) -> Result<Option<String>, String> {
    let mut lines = body.lines();
    if !lines.by_ref().any(|l| l.trim_end() == FENCE) {
        return Ok(None);
    }
    let mut code = String::new();
    loop {
        match lines.next() {
            None => return Err("the toolkit block is not closed: end it with a line of ```".into()),
            Some(l) if l.trim_end() == "```" => break,
            Some(l) => {
                code.push_str(l);
                code.push('\n');
            }
        }
    }
    if code.trim().is_empty() {
        return Err("the toolkit block is empty".into());
    }
    if lines.any(|l| l.trim_end() == FENCE) {
        return Err("a skill has one toolkit block; put all its functions there".into());
    }
    Ok(Some(code))
}

/// The module scripts import a skill's toolkit as.
pub fn module(skill: &str) -> String {
    skill.replace('-', "_")
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.into(),
        description: format!(
            "Run a Python 3 script on the computer that calls your other tools and works through what they return. You get back only what it prints. \
             Use it when a step needs three or more tool calls whose results you would only filter, join or count: many files, the pages of an API, the same check on many items. Make a single call, or a few whose output you want to read, directly.\n\n\
             In the script:\n\
             - `tools.<name>(...)` calls one of your tools with its usual arguments, passed by name, e.g. `tools.grep(pattern=\"TODO\", path=\"src\")`. It returns the text of the result (a str; `.json()` parses it, `.images` lists pictures). A failed or refused call raises `ToolError`.\n\
             - `parallel(fn, items)` runs fn on every item, 8 at a time, and returns the results in order.\n\
             - `from toolkits import <name>` imports the toolkit of a skill you listed in `skills` (deploy-preview is imported as deploy_preview).\n\
             - The standard library and the computer's files are there as usual; it starts in the home directory.\n\n\
             List every tool the script calls in `tools`, the ones its toolkits call too. When one of them may need a person's approval, the person approves the whole script before it starts. \
             These cannot be called from a script: {}. Print a short result, not raw output.",
            DIRECT_ONLY.join(", ")
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "code": { "type": "string", "description": "The Python script." },
                "tools": { "type": "array", "items": { "type": "string" }, "description": "Names of the tools it calls." },
                "skills": { "type": "array", "items": { "type": "string" }, "description": "Names of skills whose toolkits it imports." },
                "timeout_ms": { "type": "integer", "description": "Default 300000, max 600000." }
            },
            "required": ["code", "tools"],
            "additionalProperties": false
        }),
    }
}

/// What a tool call returned, as the script gets it.
#[derive(Debug, Default, Serialize)]
pub struct Reply {
    pub text: String,
    pub is_error: bool,
    /// `{ media_type, data }`
    pub images: Vec<Value>,
}

impl Reply {
    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: true, ..Self::default() }
    }
}

#[derive(Deserialize)]
struct Request {
    id: String,
    tool: String,
    input: Value,
}

/// The script's folder on the computer. Dropping it deletes the folder, and ends the
/// script when the run stopped waiting for it (Stop, or a message that interrupts).
struct Folder {
    st: AppState,
    vm: vmops::Vm,
    path: String,
    running: bool,
}

impl Drop for Folder {
    fn drop(&mut self) {
        let (st, vm, p) = (self.st.clone(), self.vm.clone(), &self.path);
        let kill = if self.running { format!("kill -KILL -- -$(cat {p}/pid) 2>/dev/null; ") } else { String::new() };
        let command = format!("{kill}rm -rf {p}");
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Err(e) = sh(&st, &vm, command).await {
                    tracing::warn!("cleaning up after a script: {e}");
                }
            });
        }
    }
}

fn exec(command: String, timeout_ms: u64) -> VmRequest {
    VmRequest::Exec { command, cwd: None, timeout_ms: Some(timeout_ms), env: HashMap::new() }
}

/// Run a command of our own and return its output; a failing one is an error.
async fn sh(st: &AppState, vm: &vmops::Vm, command: String) -> Result<String, String> {
    let out = vmops::call(st, vm, exec(command, 40_000), Duration::from_secs(60)).await?;
    if out.is_error {
        Err(out.text)
    } else {
        Ok(out.text)
    }
}

async fn write(st: &AppState, vm: &vmops::Vm, path: String, content: String) -> Result<(), String> {
    let out = vmops::call(st, vm, VmRequest::WriteFile { path, content }, Duration::from_secs(60)).await?;
    if out.is_error {
        Err(out.text)
    } else {
        Ok(())
    }
}

/// `text` in pieces of at most `max` bytes.
fn pieces(mut text: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    while text.len() > max {
        let mut at = max;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let (a, b) = text.split_at(at);
        out.push(a);
        text = b;
    }
    out.push(text);
    out
}

/// Put a reply where the script waits for it.
async fn deliver(st: &AppState, vm: &vmops::Vm, path: String, reply: &Reply) -> Result<(), String> {
    let text = serde_json::to_string(reply).map_err(|e| e.to_string())?;
    let parts = pieces(&text, REPLY_PART);
    if parts.len() == 1 {
        return write(st, vm, path, text).await;
    }
    for (i, p) in parts.iter().enumerate() {
        write(st, vm, format!("{path}.{i}"), p.to_string()).await?;
    }
    write(st, vm, path, json!({ "parts": parts.len() }).to_string()).await
}

/// Take the complete lines out of `buf`.
fn take_requests(buf: &mut String) -> Vec<Request> {
    let Some(end) = buf.rfind('\n') else { return Vec::new() };
    let rest = buf.split_off(end + 1);
    let lines = std::mem::replace(buf, rest);
    lines
        .lines()
        .filter_map(|l| serde_json::from_str::<Request>(l).ok())
        // The id names a file.
        .filter(|r| r.id.len() <= 40 && r.id.chars().all(|c| c.is_ascii_digit() || c == '-'))
        .collect()
}

/// Run a script with the `kits` (module name and code) it imports. `call` runs its n-th
/// tool call.
pub async fn run<'a>(
    st: &AppState,
    vm: &vmops::Vm,
    s: &Script,
    kits: &[(String, String)],
    call: impl Fn(usize, String, Value) -> BoxFuture<'a, Reply>,
) -> Result<VmOutput, String> {
    let dir = format!("/tmp/gx-script-{}", Uuid::new_v4().simple());
    sh(st, vm, format!("mkdir -m 700 {dir} && mkdir -p {dir}/kits/toolkits && : > {dir}/alive")).await?;
    let mut folder = Folder { st: st.clone(), vm: vm.clone(), path: dir.clone(), running: false };
    let mut files = vec![("run.py".to_string(), RUNNER.to_string()), ("script.py".to_string(), s.code.clone())];
    files.extend(kits.iter().map(|(name, code)| (format!("kits/toolkits/{name}.py"), code.clone())));
    futures::future::try_join_all(files.into_iter().map(|(f, text)| write(st, vm, format!("{dir}/{f}"), text))).await?;

    folder.running = true;
    // The shell leads the script's process group, so its pid is what `Folder` ends.
    let main = vmops::call(
        st,
        vm,
        exec(format!("echo $$ > {dir}/pid; exec python3 {dir}/run.py"), s.timeout_ms),
        Duration::from_millis(s.timeout_ms + 30_000),
    );
    tokio::pin!(main);
    let poll = |offset: usize| Box::pin(sh(st, vm, format!("python3 -I -S {dir}/run.py poll {offset}")));
    let (mut offset, mut buf, mut misses) = (0, String::new(), 0);
    let mut next = poll(offset);
    let mut waiting: VecDeque<Request> = VecDeque::new();
    let mut running = FuturesUnordered::new();
    let (mut made, mut failed) = (0, 0);
    let mut out = loop {
        tokio::select! {
            out = &mut main => break out?,
            page = &mut next => {
                match page {
                    Ok(p) => {
                        let p = p.strip_prefix('>').unwrap_or("");
                        offset += p.len();
                        buf.push_str(p);
                        waiting.extend(take_requests(&mut buf));
                        misses = 0;
                    }
                    // The computer may be busy or its node reconnecting; the script itself
                    // tells how it ends.
                    Err(e) => {
                        misses += 1;
                        if misses >= 20 {
                            return Err(format!("lost touch with the script: {e}"));
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                }
                next = poll(offset);
            }
            Some(is_error) = running.next(), if !running.is_empty() => failed += usize::from(is_error),
        }
        while running.len() < PARALLEL {
            let Some(r) = waiting.pop_front() else { break };
            made += 1;
            let reply = if made <= MAX_CALLS {
                call(made, r.tool, r.input)
            } else {
                let full = Reply::error(format!("a script may make at most {MAX_CALLS} tool calls"));
                Box::pin(std::future::ready(full))
            };
            let path = format!("{dir}/reply-{}", r.id);
            running.push(async move {
                let reply = reply.await;
                if let Err(e) = deliver(st, vm, path.clone(), &reply).await {
                    tracing::warn!("answering a script: {e}");
                    let _ =
                        deliver(st, vm, path, &Reply::error(format!("the result could not be delivered: {e}"))).await;
                }
                reply.is_error
            });
        }
    };
    folder.running = false;
    if made > 0 {
        let s = if made == 1 { "" } else { "s" };
        let failed = if failed > 0 { format!(", {failed} failed") } else { String::new() };
        out.text = format!("{}\n[{made} tool call{s}{failed}]", out.text.trim_end_matches('\n'));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scripts() {
        let s = parse(&json!({ "code": "print(1)", "tools": ["grep"], "timeout_ms": 9_999_999 })).unwrap();
        assert_eq!((s.tools, s.skills.len(), s.timeout_ms), (vec!["grep".to_string()], 0, MAX_TIMEOUT_MS));
        assert!(parse(&json!({ "tools": [] })).is_err());
        assert!(parse(&json!({ "code": "x", "tools": "grep" })).is_err());
        assert!(!callable("send_file") && callable("mcp"));
    }

    #[test]
    fn finds_the_toolkit() {
        let body = "Use it so:\n```python\nx\n```\n```python toolkit\ndef f():\n    return 1\n```\nmore";
        assert_eq!(toolkit(body).unwrap().unwrap(), "def f():\n    return 1\n");
        assert_eq!(toolkit("```python\nx\n```").unwrap(), None);
        assert!(toolkit("```python toolkit\nx = 1").is_err(), "not closed");
        assert!(toolkit("```python toolkit\n\n```").is_err(), "empty");
        assert!(toolkit("```python toolkit\na\n```\n```python toolkit\nb\n```").is_err(), "two");
        assert_eq!(module("deploy-preview"), "deploy_preview");
    }

    #[test]
    fn takes_only_whole_requests() {
        let mut buf = String::from("{\"id\":\"7-1\",\"tool\":\"grep\",\"input\":{}}\n{\"id\":\"7-2\",\"to");
        let r = take_requests(&mut buf);
        assert_eq!((r.len(), r[0].tool.as_str()), (1, "grep"));
        buf.push_str("ol\":\"glob\",\"input\":{}}\n{\"id\":\"../x\",\"tool\":\"glob\",\"input\":{}}\n");
        let r = take_requests(&mut buf);
        assert_eq!((r.len(), r[0].id.as_str()), (1, "7-2"), "an id that is a path is dropped");
        assert!(buf.is_empty());
    }

    #[test]
    fn splits_between_characters() {
        let text = "가나다라".repeat(10);
        let p = pieces(&text, 10);
        assert!(p.iter().all(|x| x.len() <= 10));
        assert_eq!(p.concat(), text);
        assert_eq!(pieces("ab", 10), vec!["ab"]);
    }

    /// The runner against files in place of a control plane.
    #[test]
    fn runner_calls_tools_through_files() {
        let dir = std::env::temp_dir().join(format!("gx-runner-test-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("kits/toolkits")).unwrap();
        let put = |f: &str, text: &str| std::fs::write(dir.join(f), text).unwrap();
        put("run.py", RUNNER);
        put("alive", "");
        put("kits/toolkits/shout_it.py", "def shout(p):\n    return tools.grep(pattern=p).upper()\n");
        put(
            "script.py",
            "from toolkits import shout_it\nprint(shout_it.shout('é'))\ntry:\n    tools.glob(pattern='x')\nexcept ToolError as e:\n    print('failed:', e)\nprint(tools.mcp(command='call a b').json()['n'])\ntools.glob(pattern='end')\n",
        );
        let py = |args: &[&str]| {
            let mut c = std::process::Command::new("python3");
            c.arg(dir.join("run.py")).args(args);
            c
        };
        let child = py(&[]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        let (mut offset, mut buf, mut seen) = (0, String::new(), Vec::new());
        while seen.len() < 4 {
            let out = py(&["poll", &offset.to_string()]).output().unwrap();
            let page = String::from_utf8(out.stdout).unwrap();
            let page = page.strip_prefix('>').expect("marked");
            assert!(!page.is_empty(), "the script made no call: {seen:?}");
            offset += page.len();
            buf.push_str(page);
            for r in take_requests(&mut buf) {
                let path = format!("reply-{}", r.id);
                match r.tool.as_str() {
                    "grep" => {
                        assert_eq!(r.input, json!({ "pattern": "é" }));
                        put(&path, r#"{"text":"found","is_error":false,"images":[]}"#);
                    }
                    "glob" => put(&path, r#"{"text":"no","is_error":true,"images":[]}"#),
                    _ => {
                        let text = r#"{"text":"{\"n\":\"가\"}","is_error":false,"images":[]}"#;
                        let parts = pieces(text, 20);
                        for (i, p) in parts.iter().enumerate() {
                            put(&format!("{path}.{i}"), p);
                        }
                        put(&path, &json!({ "parts": parts.len() }).to_string());
                    }
                }
                seen.push(r.tool);
            }
        }
        let out = child.wait_with_output().unwrap();
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(stdout, "FOUND\nfailed: no\n가\n", "{stderr}");
        assert_eq!(out.status.code(), Some(1));
        // Only the script's own frame, with its line.
        assert!(
            stderr.contains("File \"script.py\", line 8") && stderr.contains("tools.glob(pattern='end')"),
            "{stderr}"
        );
        assert!(stderr.trim_end().ends_with("ToolError: no") && !stderr.contains("run.py"), "{stderr}");
    }
}
