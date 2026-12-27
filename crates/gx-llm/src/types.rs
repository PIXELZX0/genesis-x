use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolResultPart {
    Text {
        text: String,
    },
    Image {
        media_type: String,
        data: String,
    },
    /// A file the agent sent to the person (`send_file`). The chat offers it for
    /// download; the model reads only the result's text, never this part.
    File {
        id: String,
        name: String,
        media_type: String,
        size: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Image {
        media_type: String,
        /// base64
        data: String,
        /// For a picture a person sent: its copy on the agent's computer. The model then
        /// reads where it is ([`ContentBlock::image_note`]) instead of the picture, and
        /// opens it with its own tools.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<SavedImage>,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: Vec<ToolResultPart>,
        #[serde(default)]
        is_error: bool,
    },
    /// A file a person attached to a message. The server keeps its bytes and copies it
    /// onto the agent's computer; the model reads [`ContentBlock::file_note`] instead.
    File {
        /// The attachment's id (`GET /api/attachments/{id}`).
        id: String,
        name: String,
        media_type: String,
        size: u64,
        /// Where it was placed, when that worked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computer: Option<String>,
        /// Why it could not be placed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// A provider-specific block (e.g. Anthropic `thinking`) that must be replayed
    /// unchanged to the same provider and is dropped for others.
    Opaque {
        provider: String,
        raw: Value,
    },
}

/// Where a picture a person sent was saved on the agent's computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedImage {
    /// The attachment's id (`GET /api/attachments/{id}`).
    pub id: String,
    pub name: String,
    pub size: u64,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

impl ContentBlock {
    /// What the model reads for an attached file: its name, type and size, and where
    /// it is on the computer.
    pub fn file_note(&self) -> Option<String> {
        let ContentBlock::File { name, media_type, size, path, computer, error, .. } = self else { return None };
        let what = format!("{name} ({media_type}, {})", human_size(*size));
        Some(match (path, error) {
            (Some(path), _) => {
                let on = computer.as_deref().map(|c| format!(" on computer {c}")).unwrap_or_default();
                let how = if media_type.starts_with("image/") {
                    "to look at it, open it with read_file"
                } else if media_type.starts_with("video/") || media_type.starts_with("audio/") {
                    "open it with your tools (for a video, ffmpeg can take frames to look at with read_file)"
                } else {
                    "open it with your tools"
                };
                format!("[The user attached a file: {what}. It is saved{on} at {path}; {how}.]")
            }
            (None, Some(e)) => {
                format!("[The user attached a file: {what}, but it could not be copied to a computer: {e}]")
            }
            (None, None) => format!("[The user attached a file: {what}.]"),
        })
    }

    /// What the model reads instead of a picture a person sent, once it is saved on the
    /// agent's computer: where it is, to open with `read_file`.
    pub fn image_note(&self) -> Option<String> {
        let ContentBlock::Image { media_type, file: Some(f), .. } = self else { return None };
        let on = f.computer.as_deref().map(|c| format!(" on computer {c}")).unwrap_or_default();
        Some(format!(
            "[The user sent a picture: {} ({media_type}, {}). It is saved{on} at {}; to look at it, open it with read_file.]",
            f.name,
            human_size(f.size),
            f.path
        ))
    }
}

/// 1536 -> "1.5 KB".
pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn user_text(text: impl Into<String>) -> Self {
        Self { role: Role::User, content: vec![ContentBlock::Text { text: text.into() }] }
    }
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: u32,
    /// low | medium | high | xhigh | max (Anthropic `output_config.effort`; mapped to
    /// each provider's reasoning setting where one exists).
    pub effort: Option<String>,
    /// Stable id of the conversation, for providers that key caching or metering on it.
    pub session_id: Option<String>,
    /// Keep prompt cache entries for an hour instead of five minutes (providers whose
    /// cache markers take a lifetime). Writes cost more; worth it when turns are minutes apart.
    pub long_cache: bool,
    /// What only callers of the model gateway ask for; agents leave it empty.
    pub options: ChatOptions,
}

/// Settings of OpenAI's API that go to each format as far as it has them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatOptions {
    pub sampling: Sampling,
    /// Texts that end the answer. OpenAI's Responses API has no such setting, so whoever
    /// sets this also cuts the answer.
    pub stop: Vec<String>,
    pub tool_choice: ToolChoice,
    pub parallel_tool_calls: Option<bool>,
    pub format: Option<AnswerFormat>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sampling {
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub seed: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum ToolChoice {
    #[default]
    Auto,
    /// Some tool must be called.
    Required,
    /// This tool must be called.
    Named(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnswerFormat {
    /// Any JSON object.
    Json,
    Schema {
        name: String,
        description: Option<String>,
        schema: Value,
        strict: Option<bool>,
    },
}

impl AnswerFormat {
    /// Asks for the format in words, where an API has no setting for it.
    pub fn instruction(&self) -> String {
        let only = "Answer with one JSON value only: no other text and no code fence.";
        match self {
            Self::Json => format!("{only} It must be an object."),
            Self::Schema { schema, .. } => format!("{only} It must match this JSON schema:\n{schema}"),
        }
    }

    /// `response_format` of Chat Completions; the Responses API has the same without the
    /// nesting (`text.format`).
    pub(crate) fn openai(&self, nested: bool) -> Value {
        let Self::Schema { name, description, schema, strict } = self else {
            return serde_json::json!({ "type": "json_object" });
        };
        let mut v = serde_json::json!({ "name": name, "schema": schema });
        if let Some(d) = description {
            v["description"] = d.as_str().into();
        }
        if let Some(s) = strict {
            v["strict"] = (*s).into();
        }
        if nested {
            return serde_json::json!({ "type": "json_schema", "json_schema": v });
        }
        v["type"] = "json_schema".into();
        v
    }
}

impl ChatRequest {
    /// The system prompt with the answer's format asked for in words.
    pub(crate) fn system_with_format(&self) -> String {
        match &self.options.format {
            None => self.system.clone(),
            Some(f) if self.system.is_empty() => f.instruction(),
            Some(f) => format!("{}\n\n{}", self.system, f.instruction()),
        }
    }
}

/// Set `key` of a request body when there is a value.
pub(crate) fn put<T: Serialize>(body: &mut Value, key: &str, v: &Option<T>) {
    if let Some(v) = v {
        body[key] = serde_json::json!(v);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal,
    PauseTurn,
    Other(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// All prompt tokens, cached or not.
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Of `input_tokens`, those read from the provider's prompt cache.
    #[serde(default)]
    pub cache_read_tokens: u64,
    /// Of `input_tokens`, those written to the prompt cache (providers that report it).
    #[serde(default)]
    pub cache_write_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    /// Reasoning the model shows while it thinks (Anthropic thinking, OpenAI reasoning
    /// summaries, Bedrock reasoning text). Only for display: the final block carries it.
    ThinkingDelta(String),
    ToolUseStart {
        id: String,
        name: String,
    },
    Done {
        content: Vec<ContentBlock>,
        stop_reason: StopReason,
        usage: Usage,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("provider returned HTTP {status}: {message}")]
    Api { status: u16, message: String },
    #[error("network error: {0}")]
    Http(String),
    #[error("unexpected response: {0}")]
    Protocol(String),
    #[error("provider not configured: {0}")]
    Config(String),
}

impl LlmError {
    /// Whether another provider might succeed where this one failed: rate limits,
    /// outages, overload, network and authentication problems, a model the provider
    /// does not serve. Not for requests the provider rejected as malformed or too
    /// large, which would fail anywhere.
    pub fn can_fall_back(&self) -> bool {
        match self {
            LlmError::Api { status, .. } => matches!(status, 401 | 402 | 403 | 404 | 408 | 409 | 429) || *status >= 500,
            LlmError::Http(_) | LlmError::Protocol(_) | LlmError::Config(_) => true,
        }
    }
}

/// Marker key placed in a tool input that arrived as invalid JSON (eager input
/// streaming can truncate it). The runtime answers such calls with an error result.
pub const INVALID_JSON_KEY: &str = "__gx_invalid_json";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_errors() {
        let api = |status| LlmError::Api { status, message: String::new() };
        for s in [401, 403, 404, 429, 500, 503, 529] {
            assert!(api(s).can_fall_back(), "{s}");
        }
        for s in [400, 413, 422] {
            assert!(!api(s).can_fall_back(), "{s}");
        }
        assert!(LlmError::Http("reset".into()).can_fall_back());
    }

    #[test]
    fn file_blocks_round_trip_and_read_as_a_note() {
        let raw = serde_json::json!({ "type": "file", "id": "a1", "name": "q3.pdf", "media_type": "application/pdf",
            "size": 1536, "path": "/root/Downloads/q3.pdf", "computer": "dev" });
        let b: ContentBlock = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(&b).unwrap(), raw);
        assert_eq!(
            b.file_note().unwrap(),
            "[The user attached a file: q3.pdf (application/pdf, 1.5 KB). It is saved on computer dev at /root/Downloads/q3.pdf; open it with your tools.]"
        );
        let failed = ContentBlock::File {
            id: "a2".into(),
            name: "x.bin".into(),
            media_type: "application/octet-stream".into(),
            size: 3,
            path: None,
            computer: None,
            error: Some("computer dev is stopped".into()),
        };
        assert!(failed.file_note().unwrap().ends_with("could not be copied to a computer: computer dev is stopped]"));
        assert_eq!(human_size(10 << 20), "10.0 MB");
    }
}
