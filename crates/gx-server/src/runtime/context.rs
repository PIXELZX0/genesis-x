//! What fills the model's context window. Before each model request the runtime works
//! out how many tokens each part of the request takes, with the same estimate that
//! decides when to compact (`compact.rs`). After the reply it adds the prompt tokens the
//! provider counted, saves the whole thing on the session (`sessions.context`) and sends
//! it as a `context` event, for the chat's context meter.
//!
//! The parts, in the order the model reads them:
//! - `system`: the system prompt Genesis X writes (identity, guidance, computers, session)
//! - `instructions`: the agent's own instructions
//! - `skills`: the skills and plugin skills it may load
//! - `memory`: the agent's memory prompt and the memories recalled for messages
//! - `tools`: the tool definitions
//! - `summary`: the summary that stands in for compacted messages
//! - `messages`: what people and the agent wrote, pictures and file notes
//! - `tool_results`: tool calls and what they returned, as compressed for the model
//!
//! What is left of the window is `buffer` (kept free so compaction can run before the
//! window is full: the part above the harness's compaction threshold) and `free`.
use super::compact;
use gx_llm::{ContentBlock, Message, ToolSpec};
use serde_json::{json, Value};
use std::collections::HashMap;

/// How many of the largest tools the breakdown names.
const TOP_TOOLS: usize = 8;

pub struct Inputs<'a> {
    pub model: &'a str,
    pub window: u64,
    pub compact_at: f64,
    pub system: &'a [(&'static str, String)],
    pub tools: &'a [ToolSpec],
    pub summary: Option<&'a str>,
    pub history: &'a [(i64, Message)],
    pub recalls: &'a HashMap<i64, String>,
    /// Tokens that compressing tool results took off `tool_results` (`squeeze.rs`).
    pub compressed: u64,
}

pub fn tool_tokens(t: &ToolSpec) -> u64 {
    compact::text_tokens(&t.name)
        + compact::text_tokens(&t.description)
        + compact::text_tokens(&t.input_schema.to_string())
}

pub fn breakdown(i: &Inputs) -> Value {
    let order = ["system", "instructions", "skills", "memory", "tools", "summary", "messages", "tool_results"];
    let mut parts: HashMap<&str, u64> = order.iter().map(|k| (*k, 0)).collect();
    for (kind, text) in i.system {
        *parts.entry(kind).or_default() += compact::text_tokens(text);
    }
    let mut tools: Vec<(&str, u64)> = i.tools.iter().map(|t| (t.name.as_str(), tool_tokens(t))).collect();
    *parts.get_mut("tools").unwrap() = tools.iter().map(|t| t.1).sum();
    if let Some(s) = i.summary {
        *parts.get_mut("summary").unwrap() = compact::message_tokens(&compact::summary_message(s));
    }
    for (id, m) in i.history {
        *parts.get_mut("messages").unwrap() += 4;
        for b in &m.content {
            let part = match b {
                ContentBlock::ToolUse { .. } | ContentBlock::ToolResult { .. } => "tool_results",
                _ => "messages",
            };
            *parts.get_mut(part).unwrap() += compact::block_tokens(b);
        }
        if let Some(r) = i.recalls.get(id) {
            *parts.get_mut("memory").unwrap() += compact::text_tokens(r);
        }
    }
    let used: u64 = parts.values().sum();
    let buffer = (i.window as f64 * (1.0 - i.compact_at.clamp(0.0, 1.0))).round() as u64;
    tools.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    tools.truncate(TOP_TOOLS);
    json!({
        "model": i.model,
        "window": i.window,
        "compact_at": i.compact_at,
        "parts": order.iter().map(|k| json!({ "id": k, "tokens": parts[k] })).collect::<Vec<_>>(),
        "tools": tools.iter().map(|(n, t)| json!({ "name": n, "tokens": t })).collect::<Vec<_>>(),
        "tool_count": i.tools.len(),
        "used": used,
        "compressed": i.compressed,
        "buffer": buffer,
        "free": i.window.saturating_sub(used).saturating_sub(buffer),
        "at": chrono::Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gx_llm::{Role, ToolResultPart};

    #[test]
    fn parts_add_up() {
        let system = vec![("system", "x".repeat(400)), ("instructions", "y".repeat(80)), ("skills", "z".repeat(40))];
        let tools = vec![
            ToolSpec { name: "bash".into(), description: "d".repeat(100), input_schema: json!({}) },
            ToolSpec { name: "grep".into(), description: "d".repeat(20), input_schema: json!({}) },
        ];
        let history = vec![
            (1, Message::user_text("a".repeat(40))),
            (
                2,
                Message {
                    role: Role::Assistant,
                    content: vec![ContentBlock::ToolUse {
                        id: "t".into(),
                        name: "bash".into(),
                        input: json!({"command": "ls"}),
                    }],
                },
            ),
            (
                3,
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "t".into(),
                        content: vec![ToolResultPart::Text { text: "r".repeat(400) }],
                        is_error: false,
                    }],
                },
            ),
        ];
        let recalls = HashMap::from([(1, "m".repeat(80))]);
        let v = breakdown(&Inputs {
            model: "m",
            window: 10_000,
            compact_at: 0.8,
            system: &system,
            tools: &tools,
            summary: Some("s"),
            history: &history,
            recalls: &recalls,
            compressed: 7,
        });
        assert_eq!(v["compressed"], 7);
        let part = |id: &str| {
            v["parts"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["tokens"].as_u64().unwrap()
        };
        assert_eq!(part("system"), 100);
        assert_eq!(part("instructions"), 20);
        assert_eq!(part("skills"), 10);
        assert_eq!(part("memory"), 20);
        assert!(part("summary") > 0);
        assert_eq!(part("messages"), 4 * 3 + 10);
        assert!(part("tool_results") >= 100);
        assert_eq!(v["tools"][0]["name"], "bash");
        assert_eq!(v["buffer"], 2_000);
        let sum: u64 = v["parts"].as_array().unwrap().iter().map(|p| p["tokens"].as_u64().unwrap()).sum();
        assert_eq!(v["used"].as_u64().unwrap(), sum);
        assert_eq!(v["free"].as_u64().unwrap(), 10_000 - sum - 2_000);
    }
}
