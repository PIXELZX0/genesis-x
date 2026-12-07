//! Offline development provider. Deterministic, no network:
//! * user text `run: <command>` -> a `bash` tool call with that command
//! * user text `mcp: <command>` -> an `mcp` tool call with that command line
//! * after tool results -> summarises the tool output as text
//! * anything else -> echoes the text back
use crate::*;
use futures::StreamExt;

pub(crate) fn stream(req: ChatRequest) -> EventStream {
    let last = req.messages.last().cloned();
    let (content, stop) = match last {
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
            let text = m.text();
            if !results.is_empty() {
                (
                    vec![ContentBlock::Text { text: format!("Tool output:\n{}", results.join("\n")) }],
                    StopReason::EndTurn,
                )
            } else if let Some(cmd) = text.trim().strip_prefix("mcp:") {
                if req.tools.iter().any(|t| t.name == "mcp") {
                    (
                        vec![ContentBlock::ToolUse {
                            id: format!("echo_{}", req.messages.len()),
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
                                id: format!("echo_{}", req.messages.len()),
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
                (vec![ContentBlock::Text { text: format!("Echo: {text}") }], StopReason::EndTurn)
            }
        }
        _ => (vec![ContentBlock::Text { text: "Echo: (nothing to answer)".into() }], StopReason::EndTurn),
    };
    let mut events: Vec<Result<StreamEvent, LlmError>> = Vec::new();
    for b in &content {
        match b {
            ContentBlock::Text { text } => events.push(Ok(StreamEvent::TextDelta(text.clone()))),
            ContentBlock::ToolUse { id, name, .. } => {
                events.push(Ok(StreamEvent::ToolUseStart { id: id.clone(), name: name.clone() }))
            }
            _ => {}
        }
    }
    events.push(Ok(StreamEvent::Done {
        content,
        stop_reason: stop,
        usage: Usage { input_tokens: 1, output_tokens: 1 },
    }));
    futures::stream::iter(events).boxed()
}
