//! Offline development provider. Deterministic, no network:
//! * user text `run: <command>` -> a `bash` tool call with that command
//! * user text `mcp: <command>` -> an `mcp` tool call with that command line
//! * user text `memory: {json}` -> a `memory` tool call with that input
//! * user text `tool: <name> {json}` -> a call of any offered tool with that input (in a
//!   message from another agent, after its `<agent_message …>` header)
//! * user text `system?` -> the system prompt
//! * user text `options?` -> the request's options (a temperature of 9 is refused, as
//!   models that take none do)
//! * user text holding a `<conversation>…</conversation>` block (a compaction request)
//!   -> a summary listing the `[user]` lines of that block
//! * an `<eval-judge>` request -> PASS when the answer contains the criterion, else FAIL
//! * a `<memory-review>` request -> JSON proposals from the transcript's `[user] remember: <line>`
//!   (a long-term memory line) and `[user] memo: <name> | <description> | <content>` lines
//! * a `<skill-review>` request -> JSON skills from the transcript's
//!   `[user] skill: <name> | <description> | <body>` lines
//! * a `<task>…</task>` block (a delegated task) -> handled like its contents
//! * a first line `think: <thought>` -> a thinking block with that thought, then the rest
//!   of the text is handled as usual
//! * after tool results -> summarises the tool output as text
//! * anything else -> echoes the text back
//! * model `unavailable` -> fails with HTTP 503 before streaming, for testing fallbacks
//!
//! Usage counts a stand-in prompt cache: the prefix shared with the conversation's previous
//! request is a cache read.
use crate::*;

/// Tool call ids must be unique within a conversation, also after older messages
/// were compacted away.
fn call_id() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0);
    format!("echo_{t:x}{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}
use futures::StreamExt;

/// A stand-in prompt cache, like a real provider's: the part of this prompt that is a
/// prefix of the previous prompt of the conversation is a cache read; the rest is written.
fn cache(session: &str, prompt: &str) -> usize {
    static LAST: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);
    let mut g = LAST.lock().expect("lock");
    let map = g.get_or_insert_with(Default::default);
    let shared =
        map.get(session).map(|prev| prev.bytes().zip(prompt.bytes()).take_while(|(a, b)| a == b).count()).unwrap_or(0);
    if map.len() > 1000 {
        map.clear();
    }
    map.insert(session.to_string(), prompt.to_string());
    shared
}

pub(crate) fn stream(req: ChatRequest) -> EventStream {
    if req.model == "unavailable" {
        let e = LlmError::Api { status: 503, message: "echo model 'unavailable' is down".into() };
        return Box::pin(futures::stream::iter([Err(e)]));
    }
    if req.options.sampling.temperature == Some(9.0) {
        let e = LlmError::Api { status: 400, message: "`temperature` is not supported with this model".into() };
        return Box::pin(futures::stream::iter([Err(e)]));
    }
    let last = req.messages.last().cloned();
    let mut thought: Option<String> = None;
    let (mut content, stop) = match last {
        Some(m) if m.role == Role::User => {
            let results: Vec<String> = m
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolResult { content, .. } => Some(
                        content
                            .iter()
                            .filter_map(|p| match p {
                                ToolResultPart::Text { text } => Some(text.clone()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    _ => None,
                })
                .collect();
            // Commands come from the first text block; later blocks (such as recalled
            // memories) only show up in the echo.
            let full = m.text();
            // A header saying another agent wrote the message is not part of it.
            let text = m
                .content
                .iter()
                .find_map(|b| match b {
                    ContentBlock::Text { text } if !text.starts_with("<agent_message ") => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            // A delegated task: its commands are inside the <task> block.
            let text = match text.split_once("<task>\n").and_then(|(_, r)| r.split_once("\n</task>")) {
                Some((task, _)) => task.to_string(),
                None => text,
            };
            let text = match text.strip_prefix("think: ") {
                Some(r) => {
                    let (a, b) = r.split_once('\n').unwrap_or((r, ""));
                    thought = Some(a.to_string());
                    b.to_string()
                }
                None => text,
            };
            if let Some((_, judge)) = full.split_once("<eval-judge>") {
                let part = |tag: &str| {
                    judge
                        .split_once(&format!("<{tag}>"))
                        .and_then(|(_, r)| r.split_once(&format!("</{tag}>")))
                        .map(|(x, _)| x.to_lowercase())
                        .unwrap_or_default()
                };
                let pass = part("answer").contains(part("criterion").trim());
                let verdict = if pass { "PASS\nThe answer says so." } else { "FAIL\nThe answer does not say so." };
                (vec![ContentBlock::Text { text: verdict.to_string() }], StopReason::EndTurn)
            } else if let Some((_, review)) = full.split_once("<memory-review") {
                let mut changes = Vec::new();
                for line in review.lines() {
                    if let Some(t) = line.strip_prefix("[user] remember:") {
                        changes.push(serde_json::json!({ "type": "long_term_append", "text": t.trim(), "reason": "the user asked" }));
                    } else if let Some(m) = line.strip_prefix("[user] memo:") {
                        let p: Vec<&str> = m.split('|').map(str::trim).collect();
                        if p.len() == 3 {
                            changes.push(serde_json::json!({ "type": "memo_write", "name": p[0], "description": p[1], "content": p[2], "reason": "the user asked" }));
                        }
                    }
                }
                (
                    vec![ContentBlock::Text { text: serde_json::json!({ "changes": changes }).to_string() }],
                    StopReason::EndTurn,
                )
            } else if let Some((_, review)) = full.split_once("<skill-review") {
                let mut skills = Vec::new();
                for line in review.lines() {
                    if let Some(m) = line.strip_prefix("[user] skill:") {
                        let p: Vec<&str> = m.split('|').map(str::trim).collect();
                        if p.len() == 3 {
                            skills.push(serde_json::json!({ "action": "create", "name": p[0], "description": p[1], "body": p[2], "reason": "the user asked" }));
                        }
                    }
                }
                (
                    vec![ContentBlock::Text { text: serde_json::json!({ "skills": skills }).to_string() }],
                    StopReason::EndTurn,
                )
            } else if let Some(conv) =
                full.split_once("<conversation>").and_then(|(_, r)| r.split_once("</conversation>"))
            {
                let asks: Vec<&str> = conv.0.lines().filter(|l| l.starts_with("[user]")).collect();
                (
                    vec![ContentBlock::Text { text: format!("Echo summary. Requests:\n{}", asks.join("\n")) }],
                    StopReason::EndTurn,
                )
            } else if !results.is_empty() {
                (
                    vec![ContentBlock::Text { text: format!("Tool output:\n{}", results.join("\n")) }],
                    StopReason::EndTurn,
                )
            } else if text.trim() == "system?" {
                (vec![ContentBlock::Text { text: req.system.clone() }], StopReason::EndTurn)
            } else if text.trim() == "options?" {
                (vec![ContentBlock::Text { text: format!("{:?}", req.options) }], StopReason::EndTurn)
            } else if let Some(rest) = text.trim().strip_prefix("tool:") {
                let (name, args) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), "{}"));
                match (req.tools.iter().any(|t| t.name == name), serde_json::from_str::<serde_json::Value>(args)) {
                    (false, _) => (
                        vec![ContentBlock::Text { text: format!("No tool named {name} is offered.") }],
                        StopReason::EndTurn,
                    ),
                    (true, Err(e)) => {
                        (vec![ContentBlock::Text { text: format!("Invalid JSON: {e}") }], StopReason::EndTurn)
                    }
                    (true, Ok(input)) => {
                        (vec![ContentBlock::ToolUse { id: call_id(), name: name.into(), input }], StopReason::ToolUse)
                    }
                }
            } else if let Some(args) = text.trim().strip_prefix("memory:") {
                match (req.tools.iter().any(|t| t.name == "memory"), serde_json::from_str::<serde_json::Value>(args)) {
                    (false, _) => (
                        vec![ContentBlock::Text { text: "The memory tool is not enabled for this agent.".into() }],
                        StopReason::EndTurn,
                    ),
                    (true, Err(e)) => {
                        (vec![ContentBlock::Text { text: format!("Invalid JSON: {e}") }], StopReason::EndTurn)
                    }
                    (true, Ok(input)) => (
                        vec![ContentBlock::ToolUse { id: call_id(), name: "memory".into(), input }],
                        StopReason::ToolUse,
                    ),
                }
            } else if let Some(cmd) = text.trim().strip_prefix("mcp:") {
                if req.tools.iter().any(|t| t.name == "mcp") {
                    (
                        vec![ContentBlock::ToolUse {
                            id: call_id(),
                            name: "mcp".into(),
                            input: serde_json::json!({ "command": cmd.trim() }),
                        }],
                        StopReason::ToolUse,
                    )
                } else {
                    (vec![ContentBlock::Text { text: "This agent has no MCP servers.".into() }], StopReason::EndTurn)
                }
            } else if let Some(cmd) = text.trim().strip_prefix("run:") {
                let has_bash = req.tools.iter().any(|t| t.name == "bash");
                if has_bash {
                    (
                        vec![
                            ContentBlock::Text { text: "Running it.".into() },
                            ContentBlock::ToolUse {
                                id: call_id(),
                                name: "bash".into(),
                                input: serde_json::json!({ "command": cmd.trim() }),
                            },
                        ],
                        StopReason::ToolUse,
                    )
                } else {
                    (
                        vec![ContentBlock::Text { text: "The bash tool is not enabled for this agent.".into() }],
                        StopReason::EndTurn,
                    )
                }
            } else {
                (vec![ContentBlock::Text { text: format!("Echo: {full}") }], StopReason::EndTurn)
            }
        }
        _ => (vec![ContentBlock::Text { text: "Echo: (nothing to answer)".into() }], StopReason::EndTurn),
    };
    if let Some(t) = thought {
        content.insert(
            0,
            ContentBlock::Opaque {
                provider: "echo".into(),
                raw: serde_json::json!({ "type": "thinking", "thinking": t }),
            },
        );
    }
    let mut events: Vec<Result<StreamEvent, LlmError>> = Vec::new();
    for b in &content {
        match b {
            ContentBlock::Opaque { raw, .. } => {
                events.push(Ok(StreamEvent::ThinkingDelta(raw["thinking"].as_str().unwrap_or_default().into())))
            }
            ContentBlock::Text { text } => events.push(Ok(StreamEvent::TextDelta(text.clone()))),
            ContentBlock::ToolUse { id, name, .. } => {
                events.push(Ok(StreamEvent::ToolUseStart { id: id.clone(), name: name.clone() }))
            }
            _ => {}
        }
    }
    // Roughly four characters per token, like a real model's count.
    let prompt = format!("{}{}", req.system, serde_json::to_string(&req.messages).unwrap_or_default());
    let output_chars = serde_json::to_string(&content).map(|s| s.len()).unwrap_or(0);
    let cached = req.session_id.as_deref().map(|s| cache(s, &prompt)).unwrap_or(0);
    let usage = Usage {
        input_tokens: (prompt.len() as u64).div_ceil(4),
        output_tokens: (output_chars as u64).div_ceil(4),
        cache_read_tokens: cached as u64 / 4,
        cache_write_tokens: (prompt.len() - cached) as u64 / 4,
    };
    events.push(Ok(StreamEvent::Done { content, stop_reason: stop, usage }));
    futures::stream::iter(events).boxed()
}
