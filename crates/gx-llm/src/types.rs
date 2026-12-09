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
    Text { text: String },
    Image { media_type: String, data: String },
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
    /// A provider-specific block (e.g. Anthropic `thinking`) that must be replayed
    /// unchanged to the same provider and is dropped for others.
    Opaque {
        provider: String,
        raw: Value,
    },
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
    ToolUseStart { id: String, name: String },
    Done { content: Vec<ContentBlock>, stop_reason: StopReason, usage: Usage },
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
}
