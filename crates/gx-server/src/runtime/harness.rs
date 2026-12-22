//! Per-agent harness settings (`agents.harness`, JSON): how the runtime manages the
//! context window. Every field is optional, so older rows and partial updates keep
//! working; [`Harness::validate`] checks what people send.
use super::policy::{self, Action, Rule};
use serde::{Deserialize, Serialize};

/// Model turns per run when the agent sets no limit.
pub const DEFAULT_MAX_TURNS: i32 = 200;
/// A turn limit of -1 means no limit: the run goes on until the model stops calling
/// tools, is cancelled, or runs out of its token budget.
pub const UNLIMITED_TURNS: i32 = -1;

/// Whether a turn limit is -1 (no limit) or 1–1,000.
fn valid_turns(t: i32) -> bool {
    t == UNLIMITED_TURNS || (1..=1_000).contains(&t)
}
pub const MAX_FALLBACKS: usize = 5;

/// Another provider and model to try when the agent's own fails.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fallback {
    pub credential_id: uuid::Uuid,
    pub model: String,
}

/// Whether the agent may write skills, and whether they need a person to publish them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillWrites {
    #[default]
    Off,
    Draft,
    Publish,
}

/// What happens after a session goes quiet: nothing, proposals for a person to apply,
/// or changes saved at once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryReview {
    #[default]
    Off,
    Suggest,
    Auto,
}

/// Prompt cache lifetime. An hour costs more to write (2x input instead of 1.25x) and
/// pays off when turns are more than five minutes apart, as in chats and approvals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheTtl {
    #[default]
    #[serde(rename = "5m")]
    Minutes,
    #[serde(rename = "1h")]
    Hour,
}

/// Turns a subagent may take when the agent sets no limit.
pub const DEFAULT_DELEGATE_TURNS: i32 = 30;

/// Whether the agent may hand tasks to subagents, and their limits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Delegation {
    /// Other agents it may delegate to; it may always delegate to itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<uuid::Uuid>,
    /// Turns a subagent may take; -1 for no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_tokens: Option<u64>,
}

/// Whether the agent may write to other agents (`message` with `to`), and to which.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Messaging {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<uuid::Uuid>,
}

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
    matches!(kind, "schedule" | "webhook" | "api" | "delegate" | "channel" | "room" | "agent")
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
    /// Send the model long tool results compressed (`squeeze.rs`); on when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compress_results: Option<bool>,
    /// Agents with the shell may run scripts that call their tools (`script.rs`); on when
    /// unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripts: Option<bool>,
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
    /// Tried in order when the agent's provider fails (rate limits, outages, auth).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<Fallback>,
    /// Model turns per run; -1 for no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<i32>,
    /// Input plus output tokens one session may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_tokens: Option<u64>,
    /// Input plus output tokens the agent may use per UTC day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_tokens: Option<u64>,
    /// The library skills this agent sees; unset means every published skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<uuid::Uuid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_writes: Option<SkillWrites>,
    /// Set when the agent may delegate tasks to subagents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<Delegation>,
    /// Set when the agent may write to other agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messaging: Option<Messaging>,
    /// Review finished sessions for things to remember.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_review: Option<MemoryReview>,
    /// Turn hard sessions into skills once they go quiet (drafts or published, as
    /// `skill_writes` says; nothing while it is off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_review: Option<bool>,
    /// How long the provider keeps the prompt cache: 5 minutes (the default) or an hour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_ttl: Option<CacheTtl>,
}

impl Harness {
    /// What a new agent starts with when nobody sends settings: subagents on, with the
    /// default limits.
    pub fn for_new_agent() -> Self {
        Self { delegation: Some(Delegation::default()), ..Self::default() }
    }

    /// Ask for the 1-hour prompt cache.
    pub fn long_cache(&self) -> bool {
        self.cache_ttl == Some(CacheTtl::Hour)
    }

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
        if self.fallbacks.len() > MAX_FALLBACKS {
            return Err(format!("at most {MAX_FALLBACKS} fallbacks"));
        }
        if self.fallbacks.iter().any(|f| f.model.trim().is_empty()) {
            return Err("every fallback needs a model".into());
        }
        if let Some(t) = self.max_turns {
            if !valid_turns(t) {
                return Err("turns per run must be between 1 and 1,000, or -1 for no limit".into());
            }
        }
        if self.session_tokens == Some(0) || self.daily_tokens == Some(0) {
            return Err("token budgets must be above zero (leave them empty for no limit)".into());
        }
        if let Some(d) = &self.delegation {
            if d.max_turns.is_some_and(|t| !valid_turns(t)) {
                return Err("turns per subagent must be between 1 and 1,000, or -1 for no limit".into());
            }
            if d.session_tokens == Some(0) {
                return Err("tokens per subagent must be above zero (leave it empty for no limit)".into());
            }
            if d.agents.len() > 50 {
                return Err("at most 50 agents to delegate to".into());
            }
        }
        if self.messaging.as_ref().is_some_and(|m| m.agents.len() > 50) {
            return Err("at most 50 agents to write to".into());
        }
        policy::validate(&self.policy)
    }

    /// Model turns one run may take; None when there is no limit.
    pub fn max_turns(&self) -> Option<usize> {
        let t = self.max_turns.unwrap_or(DEFAULT_MAX_TURNS);
        usize::try_from(t).ok()
    }

    pub fn approval_timeout_mins(&self) -> u32 {
        self.approval_timeout_mins.unwrap_or(DEFAULT_APPROVAL_TIMEOUT_MINS)
    }

    pub fn compress_results(&self) -> bool {
        self.compress_results.unwrap_or(true)
    }

    pub fn scripts(&self) -> bool {
        self.scripts.unwrap_or(true)
    }

    pub fn compact_at(&self) -> f64 {
        self.compact_at.unwrap_or(DEFAULT_COMPACT_AT)
    }
}

/// A context window for a model id, for providers whose model list does not report one.
/// Ids may carry a gateway prefix (`anthropic/claude-…`), a region prefix
/// (`us.anthropic.claude-…`) or a version suffix (`…-v1:0`, `@20251001`).
pub fn guess_window(model: &str) -> u64 {
    let m = model.to_ascii_lowercase();
    let has = |s: &str| m.contains(s);
    if let Some(w) = claude_window(&m) {
        w
    } else if has("gemini") || has("gpt-4.1") {
        1_000_000
    } else if has("gpt-5") || has("codex") {
        400_000
    } else if has("o3") || has("o4-") || m.ends_with("o4") {
        200_000
    } else {
        128_000
    }
}

/// Claude 4.6 and later, and every Fable and Mythos model, take 1M tokens; earlier
/// models 200K (their 1M beta needs a header Genesis X does not send).
fn claude_window(m: &str) -> Option<u64> {
    let i = m.find("claude")?;
    let rest = &m[i + "claude".len()..];
    if rest.contains("fable") || rest.contains("mythos") {
        return Some(1_000_000);
    }
    // `claude-opus-4-6`, `claude-sonnet-5`, `claude-haiku-4-5-20251001`; older ids put
    // the version first (`claude-3-5-sonnet`).
    let parts: Vec<&str> = rest.split(['-', '.', '@', ':', '_']).filter(|p| !p.is_empty()).collect();
    let family = parts.iter().position(|p| matches!(*p, "opus" | "sonnet" | "haiku"))?;
    let num = |s: Option<&&str>| s.filter(|s| s.len() == 1).and_then(|s| s.parse::<u32>().ok());
    let Some(major) = num(parts.get(family + 1)) else { return Some(200_000) };
    let minor = num(parts.get(family + 2)).unwrap_or(0);
    Some(if major >= 5 || (major == 4 && minor >= 6) { 1_000_000 } else { 200_000 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_by_model() {
        assert_eq!(guess_window("claude-opus-5-5"), 1_000_000);
        assert_eq!(guess_window("us.anthropic.claude-sonnet-5-5"), 1_000_000);
        assert_eq!(guess_window("anthropic/claude-opus-4.6"), 1_000_000);
        assert_eq!(guess_window("global.anthropic.claude-opus-4-6-v1"), 1_000_000);
        assert_eq!(guess_window("claude-fable-5-2"), 1_000_000);
        assert_eq!(guess_window("claude-haiku-5-5"), 1_000_000);
        assert_eq!(guess_window("claude-haiku-4-5-20251001"), 200_000);
        assert_eq!(guess_window("claude-haiku-4-5@20251001"), 200_000);
        assert_eq!(guess_window("us.anthropic.claude-sonnet-4-5-20250929-v1:0"), 200_000);
        assert_eq!(guess_window("claude-sonnet-4-20250514"), 200_000);
        assert_eq!(guess_window("claude-3-5-sonnet-20241022"), 200_000);
        assert_eq!(guess_window("claude-opus-4-1"), 200_000);
        assert_eq!(guess_window("gemini-3-pro"), 1_000_000);
        assert_eq!(guess_window("openai/gpt-5.5"), 400_000);
        assert_eq!(guess_window("o4-mini"), 200_000);
        assert_eq!(guess_window("gpt-4o"), 128_000);
        assert_eq!(guess_window("llama-4"), 128_000);
    }

    #[test]
    fn validates_and_tolerates_unknown_json() {
        assert!(Harness { compact_at: Some(0.99), ..Default::default() }.validate().is_err());
        assert!(Harness { context_window: Some(100), ..Default::default() }.validate().is_err());
        let h = Harness::from_json(&serde_json::json!({ "compact_at": 0.5, "future_field": 1 }));
        assert_eq!(h.compact_at(), 0.5);
        assert_eq!(Harness::from_json(&serde_json::json!("garbage")), Harness::default());
    }

    #[test]
    fn validates_fallbacks_and_budgets() {
        let f = |model: &str| Fallback { credential_id: uuid::Uuid::nil(), model: model.into() };
        let ok = Harness { fallbacks: vec![f("a")], max_turns: Some(10), daily_tokens: Some(1), ..Default::default() };
        assert!(ok.validate().is_ok());
        assert_eq!(ok.max_turns(), Some(10));
        assert_eq!(Harness::default().max_turns(), Some(DEFAULT_MAX_TURNS as usize));
        let unlimited = Harness { max_turns: Some(UNLIMITED_TURNS), ..Default::default() };
        assert!(unlimited.validate().is_ok());
        assert_eq!(unlimited.max_turns(), None);
        assert!(Harness { max_turns: Some(-2), ..Default::default() }.validate().is_err());
        assert!(Harness { max_turns: Some(1_001), ..Default::default() }.validate().is_err());
        assert!(Harness { fallbacks: vec![f(" ")], ..Default::default() }.validate().is_err());
        assert!(Harness { fallbacks: vec![f("a"); 6], ..Default::default() }.validate().is_err());
        assert!(Harness { max_turns: Some(0), ..Default::default() }.validate().is_err());
        assert!(Harness { session_tokens: Some(0), ..Default::default() }.validate().is_err());
    }

    #[test]
    fn new_agents_may_delegate() {
        let h = Harness::for_new_agent();
        assert_eq!(h.delegation, Some(Delegation::default()));
        assert_eq!(serde_json::to_value(&h).unwrap(), serde_json::json!({ "delegation": {} }));
    }

    #[test]
    fn validates_delegation() {
        let d = |max_turns, session_tokens| Harness {
            delegation: Some(Delegation { agents: vec![], max_turns, session_tokens }),
            ..Default::default()
        };
        assert!(d(None, None).validate().is_ok());
        assert!(d(Some(30), Some(1000)).validate().is_ok());
        assert!(d(Some(0), None).validate().is_err());
        assert!(d(Some(-1), None).validate().is_ok());
        assert!(d(Some(-5), None).validate().is_err());
        assert!(d(None, Some(0)).validate().is_err());
        let h: Harness = serde_json::from_value(serde_json::json!({ "delegation": {} })).unwrap();
        assert_eq!(h.delegation, Some(Delegation::default()));
    }
}
