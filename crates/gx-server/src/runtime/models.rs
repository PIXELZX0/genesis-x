//! Which models a run may use, in order: those of the agent's model rule (or its own
//! model), then the fallbacks of its harness settings. A run keeps to one model while it
//! works, for the prompt cache, and moves on when that model fails or, as the rule says,
//! when its provider has no room (see [`throttle`]).
use super::{
    provider_for,
    throttle::{self, Busy, Permit},
    tools::AgentRow,
    RunError,
};
use crate::state::AppState;
use gx_llm::{ChatRequest, Message, Provider, Role};
use sha2::{Digest, Sha256};
use std::time::Duration;
use uuid::Uuid;

/// How a model rule picks among its models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// The first, and the next ones when it fails.
    Order,
    /// Each session gets one of them, as often as its weight says, and keeps it.
    Balance,
}

impl Strategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::Balance => "balance",
        }
    }

    fn parse(s: &str) -> Self {
        if s == "balance" {
            Self::Balance
        } else {
            Self::Order
        }
    }
}

/// What a run does when the provider of its model is at a limit set on the Providers page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnLimit {
    /// Use the next model that has room; wait only when none has.
    Next,
    /// Wait for the model, and use the next one only when the wait is over.
    Wait,
}

impl OnLimit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Wait => "wait",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub credential: Option<Uuid>,
    pub model: String,
}

/// Put a rule's models (with their weights) in the order the session `key` tries them.
fn order(strategy: Strategy, models: Vec<(Choice, i32)>, key: Uuid) -> Vec<Choice> {
    if strategy == Strategy::Order {
        return models.into_iter().map(|(c, _)| c).collect();
    }
    // Weighted rendezvous hashing: a session always gets the same order, each model comes
    // first as often as its weight says, and a change to the rule moves few sessions.
    let mut scored: Vec<(f64, Choice)> = models
        .into_iter()
        .map(|(c, weight)| {
            let mut h = Sha256::new();
            h.update(key.as_bytes());
            h.update(c.credential.unwrap_or_default().as_bytes());
            h.update(c.model.as_bytes());
            let n = u64::from_be_bytes(h.finalize()[..8].try_into().expect("8 bytes"));
            let unit = (n as f64 + 1.0) / (u64::MAX as f64 + 2.0);
            (-unit.ln() / f64::from(weight.max(1)), c)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().map(|(_, c)| c).collect()
}

/// The models of one run and the one in use.
pub struct Lineup {
    choices: Vec<Choice>,
    failed: Vec<bool>,
    active: usize,
    on_limit: OnLimit,
}

impl Lineup {
    fn new(choices: Vec<Choice>, on_limit: OnLimit) -> Self {
        Self { failed: vec![false; choices.len()], choices, active: 0, on_limit }
    }

    /// The models of an agent for the session (or other piece of work) `key`.
    pub async fn load(st: &AppState, agent: &AgentRow, key: Uuid) -> Result<Self, RunError> {
        let mut choices = Vec::new();
        let mut on_limit = OnLimit::Wait;
        if let Some(rule) = agent.model_rule_id {
            let row: Option<(String, String)> =
                sqlx::query_as("SELECT strategy, on_limit FROM model_rules WHERE id = $1")
                    .bind(rule)
                    .fetch_optional(&st.db)
                    .await
                    .map_err(super::re)?;
            if let Some((strategy, limit)) = row {
                let models: Vec<(Uuid, String, i32)> = sqlx::query_as(
                    "SELECT credential_id, model, weight FROM model_rule_models WHERE rule_id = $1 ORDER BY position",
                )
                .bind(rule)
                .fetch_all(&st.db)
                .await
                .map_err(super::re)?;
                let models =
                    models.into_iter().map(|(c, model, w)| (Choice { credential: Some(c), model }, w)).collect();
                choices = order(Strategy::parse(&strategy), models, key);
                if limit == "next" {
                    on_limit = OnLimit::Next;
                }
            }
        }
        if choices.is_empty() {
            choices.push(Choice { credential: agent.credential_id, model: agent.model.clone() });
        }
        for f in agent.harness().fallbacks {
            let c = Choice { credential: Some(f.credential_id), model: f.model };
            if !choices.contains(&c) {
                choices.push(c);
            }
        }
        Ok(Self::new(choices, on_limit))
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn current(&self) -> &Choice {
        &self.choices[self.active]
    }

    pub fn at(&self, i: usize) -> &Choice {
        &self.choices[i]
    }

    /// The model in use failed: go on with the first that has not. False when none is left.
    pub fn fail(&mut self) -> bool {
        self.failed[self.active] = true;
        match self.failed.iter().position(|f| !f) {
            Some(i) => {
                self.active = i;
                true
            }
            None => false,
        }
    }

    /// The provider of the model in use, or of the next one when that provider is gone.
    pub async fn open(&mut self, st: &AppState) -> Result<Provider, RunError> {
        let mut first = None;
        loop {
            match provider_for(st, self.current().credential).await {
                Ok(p) => return Ok(p),
                Err(e) => {
                    tracing::warn!("model {} is unusable: {e}", self.current().model);
                    let e = first.get_or_insert(e.0).clone();
                    if !self.fail() {
                        return Err(RunError(e));
                    }
                }
            }
        }
    }

    /// Get room for a call of about `tokens`, on the model in use or, as [`OnLimit`] says,
    /// on another one, which is in use from then on. `waiting` is called when the call has
    /// to wait. None for a model without a provider, which has no limits.
    pub async fn enter(
        &mut self,
        st: &AppState,
        tokens: u64,
        waiting: impl Fn(&Busy),
    ) -> Result<Option<Permit>, RunError> {
        let left: Vec<usize> = std::iter::once(self.active)
            .chain((0..self.choices.len()).filter(|i| *i != self.active && !self.failed[*i]))
            .collect();
        let room = async |i: usize, at_most: Option<Duration>| match self.choices[i].credential {
            Some(c) => throttle::enter(st, c, tokens, at_most).await.map(|p| (i, Some(p))),
            None => Ok((i, None)),
        };
        let mut busy = None;
        let got = 'got: {
            if self.on_limit == OnLimit::Next {
                for i in &left {
                    match room(*i, Some(Duration::ZERO)).await {
                        Ok(p) => break 'got Some(p),
                        Err(b) => busy.get_or_insert(b),
                    };
                }
                // None has room: take the first that gets some.
                if let Some(b) = &busy {
                    waiting(b);
                }
                let all = left.iter().map(|i| Box::pin(room(*i, None)));
                break 'got futures::future::select_ok(all).await.ok().map(|(p, _)| p);
            }
            for i in &left {
                match room(*i, Some(Duration::ZERO)).await {
                    Ok(p) => break 'got Some(p),
                    Err(b) => waiting(busy.get_or_insert(b)),
                }
                if let Ok(p) = room(*i, None).await {
                    break 'got Some(p);
                }
            }
            None
        };
        match got {
            Some((i, permit)) => {
                self.active = i;
                Ok(permit)
            }
            None => Err(RunError(busy.map(|b| b.to_string()).unwrap_or_default())),
        }
    }
}

/// Ask the agent's model one question outside a conversation (reviews, the eval judge) and
/// return its answer's text. The tokens count toward the agent's day.
pub async fn ask(
    st: &AppState,
    agent: &AgentRow,
    key: Uuid,
    system: &str,
    prompt: String,
    max_tokens: u32,
) -> Result<String, String> {
    let mut lineup = Lineup::load(st, agent, key).await.map_err(|e| e.0)?;
    let tokens = super::compact::request_tokens(system, &[], &[Message::user_text(&prompt)]);
    loop {
        let permit = lineup.enter(st, tokens, |_| {}).await.map_err(|e| e.0)?;
        let entered = lineup.active();
        let provider = lineup.open(st).await.map_err(|e| e.0)?;
        if lineup.active() != entered {
            continue; // Its provider is gone; the next one needs room of its own.
        }
        let Choice { credential, model } = lineup.current().clone();
        let req = ChatRequest {
            model: model.clone(),
            system: system.into(),
            messages: vec![Message::user_text(&prompt)],
            tools: Vec::new(),
            max_tokens,
            effort: None,
            session_id: None,
            long_cache: false,
        };
        match provider.complete(req).await {
            Ok((content, _, usage)) => {
                if let Some(p) = &permit {
                    p.settle(&usage);
                }
                super::add_agent_usage(st, agent.id, (credential, &model), &usage).await;
                return Ok(Message { role: Role::Assistant, content }.text());
            }
            Err(e) if e.can_fall_back() && lineup.fail() => {
                tracing::warn!("{model} failed, falling back to {}: {e}", lineup.current().model);
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(model: &str) -> Choice {
        Choice { credential: Some(Uuid::nil()), model: model.into() }
    }

    #[test]
    fn order_keeps_the_rule_order() {
        let o = order(Strategy::Order, vec![(c("a"), 1), (c("b"), 9)], Uuid::new_v4());
        assert_eq!(o, vec![c("a"), c("b")]);
    }

    #[test]
    fn balance_follows_weights_and_keeps_a_session_on_its_model() {
        let models = || vec![(c("a"), 3), (c("b"), 1)];
        let mut first_a = 0;
        for i in 0..4_000u128 {
            let key = Uuid::from_u128(i);
            let o = order(Strategy::Balance, models(), key);
            assert_eq!(o.len(), 2);
            assert_eq!(o, order(Strategy::Balance, models(), key));
            first_a += u32::from(o[0] == c("a"));
        }
        // Three quarters of 4,000, give or take.
        assert!((2_880..=3_120).contains(&first_a), "{first_a}");
    }

    #[test]
    fn a_failed_model_is_not_tried_again() {
        let mut l = Lineup::new(vec![c("a"), c("b"), c("d")], OnLimit::Next);
        // Moved to b because a had no room; when b fails, a gets its chance.
        l.active = 1;
        assert!(l.fail());
        assert_eq!(l.current().model, "a");
        assert!(l.fail());
        assert_eq!(l.current().model, "d");
        assert!(!l.fail());
    }
}
