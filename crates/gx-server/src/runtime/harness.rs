//! Per-agent harness settings (`agents.harness`, JSON): how the runtime manages the
//! context window. Every field is optional, so older rows and partial updates keep
//! working; [`Harness::validate`] checks what people send.
use super::policy::{self, Action, Rule};
use serde::{Deserialize, Serialize};

/// Minutes a tool call waits for a person before it is denied.
pub const DEFAULT_APPROVAL_TIMEOUT_MINS: u32 = 30;

/// What runs nobody watches (schedules, webhooks, API tasks) do with a call that needs approval.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unattended {
    #[default]
    Wait,
    Deny,
}

/// Session kinds nobody is watching as they run.
pub fn unattended_kind(kind: &str) -> bool {
    matches!(kind, "schedule" | "webhook" | "api")
}

/// Fraction of the context window at which the conversation is compacted.
pub const DEFAULT_COMPACT_AT: f64 = 0.75;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Harness {
    /// The model's context window in tokens; guessed from the model id when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// Compact when a request would fill this fraction of the window (0.3–0.95).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<f64>,
    /// Tool policy rules, first match wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<Rule>,
    /// What calls no rule matches do (default allow).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_default: Option<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_timeout_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unattended: Option<Unattended>,
}

impl Harness {
    pub fn from_json(v: &serde_json::Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(w) = self.context_window {
            if !(8_000..=10_000_000).contains(&w) {
                return Err("context window must be between 8,000 and 10,000,000 tokens".into());
            }
        }
        if let Some(c) = self.compact_at {
            if !(0.3..=0.95).contains(&c) {
                return Err("compact_at must be between 0.3 and 0.95".into());
            }
        }
        if let Some(m) = self.approval_timeout_mins {
            if !(1..=10_080).contains(&m) {
                return Err("the approval timeout must be between 1 minute and 7 days".into());
            }
        }
        policy::validate(&self.policy)
    }

    pub fn approval_timeout_mins(&self) -> u32 {
        self.approval_timeout_mins.unwrap_or(DEFAULT_APPROVAL_TIMEOUT_MINS)
    }

    pub fn window(&self, model: &str) -> u64 {
        self.context_window.map(u64::from).unwrap_or_else(|| guess_window(model))
    }

    pub fn compact_at(&self) -> f64 {
        self.compact_at.unwrap_or(DEFAULT_COMPACT_AT)
    }
}

/// A conservative context window for a model id. Ids may carry a gateway prefix
/// (`anthropic/claude-…`) or a region prefix (`us.anthropic.claude-…`).
pub fn guess_window(model: &str) -> u64 {
    let m = model.to_ascii_lowercase();
    let has = |s: &str| m.contains(s);
    if has("gemini") || has("gpt-4.1") {
        1_000_000
    } else if has("gpt-5") || has("codex") {
        400_000
    } else if has("claude") || has("o3") || has("o4") {
        200_000
    } else {
        128_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_by_model() {
        assert_eq!(guess_window("claude-opus-5-5"), 200_000);
        assert_eq!(guess_window("us.anthropic.claude-sonnet-5-5"), 200_000);
        assert_eq!(guess_window("gemini-3-pro"), 1_000_000);
        assert_eq!(guess_window("openai/gpt-5.5"), 400_000);
        assert_eq!(guess_window("llama-4"), 128_000);
        let h = Harness { context_window: Some(32_000), ..Default::default() };
        assert_eq!(h.window("claude-opus-5-5"), 32_000);
    }

    #[test]
    fn validates_and_tolerates_unknown_json() {
        assert!(Harness { compact_at: Some(0.99), ..Default::default() }.validate().is_err());
        assert!(Harness { context_window: Some(100), ..Default::default() }.validate().is_err());
        let h = Harness::from_json(&serde_json::json!({ "compact_at": 0.5, "future_field": 1 }));
        assert_eq!(h.compact_at(), 0.5);
        assert_eq!(Harness::from_json(&serde_json::json!("garbage")), Harness::default());
    }
}
