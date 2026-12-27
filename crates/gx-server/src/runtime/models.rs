//! Which models a run may use: those its agent's model rule leads to (or its own model),
//! then the fallbacks of its harness settings. A run keeps to one model while it works, for
//! the prompt cache, and moves on along the rule's wires when that model fails or its
//! provider has no room (see [`throttle`]).
use super::{
    provider_for,
    route::{self, Decisions},
    rule_graph::{Graph, Kind, OnLimit},
    throttle::{self, Busy, Permit},
    tools::AgentRow,
    RunError,
};
use crate::state::AppState;
use gx_llm::{ChatRequest, Message, Provider, Role};
use sha2::{Digest, Sha256};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub credential: Option<Uuid>,
    pub model: String,
}

#[derive(Debug)]
enum Step {
    Model {
        choice: Choice,
        /// Where to go when it fails, and when its provider has no room.
        fail: Option<usize>,
        limit: Option<usize>,
    },
    /// The branches of a split, or the routes of a router, in the order this run takes them.
    Split { branches: Vec<usize>, on_limit: OnLimit },
}

#[derive(Clone, Copy, PartialEq)]
enum Why {
    Failed,
    Full,
}

/// Put a split's branches (each the id of the node it leads to, with its weight) in the
/// order the conversation `key` takes them: weighted rendezvous hashing, so a conversation
/// always gets the same order, each branch comes first as often as its weight says, and a
/// change to the rule moves few conversations.
fn order(key: Uuid, split: &str, branches: Vec<(usize, &str, u32)>) -> Vec<usize> {
    let mut scored: Vec<(f64, usize)> = Vec::new();
    for (i, (to, id, weight)) in branches.iter().enumerate() {
        // Two branches to the same node count as two.
        let nth = branches[..i].iter().filter(|b| b.1 == *id).count();
        let mut h = Sha256::new();
        h.update(key.as_bytes());
        h.update(format!("{split}\n{id}\n{nth}"));
        let n = u64::from_be_bytes(h.finalize()[..8].try_into().expect("8 bytes"));
        let unit = (n as f64 + 1.0) / (u64::MAX as f64 + 2.0);
        scored.push((-unit.ln() / f64::from((*weight).max(1)), *to));
    }
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().map(|(_, to)| to).collect()
}

/// Where a router's wires lead, in the order this run takes them: the likeliest route
/// first, and what its `else` wire leads to last. When no route is likely enough, the
/// likeliest leads nowhere or nothing was `decided`, `else` comes first.
fn ranked(g: &Graph, router: &str, routes: usize, min_probability: f64, decided: Option<&Vec<f64>>) -> Vec<usize> {
    let likely = |i: usize| decided.and_then(|d| d.get(i)).copied().unwrap_or(0.0);
    let mut by_chance: Vec<usize> = (0..routes).collect();
    by_chance.sort_by(|a, b| likely(*b).total_cmp(&likely(*a)));
    let to = |i: &usize| g.target(router, &i.to_string());
    let sure = decided.is_some()
        && by_chance.first().is_some_and(|first| likely(*first) >= min_probability && to(first).is_some());
    let mut list: Vec<usize> = by_chance.iter().filter_map(to).collect();
    if let Some(other) = g.target(router, "else") {
        list.insert(if sure { list.len() } else { 0 }, other);
    }
    list
}

/// The models of one run and the one in use.
#[derive(Debug)]
pub struct Lineup {
    steps: Vec<Step>,
    /// The agent's own fallbacks, for when the rule leads nowhere any more.
    fallbacks: Vec<usize>,
    failed: Vec<bool>,
    /// Models passed over only because they were full.
    passed: Vec<usize>,
    /// The splits and routers on the way to the model in use, the latest last.
    splits: Vec<usize>,
    active: usize,
}

impl Lineup {
    /// None when the rule leads to no model.
    fn new(rule: Option<&Graph>, decided: &Decisions, own: Choice, fallbacks: Vec<Choice>, key: Uuid) -> Option<Self> {
        let mut steps: Vec<Step> = Vec::new();
        let start = match rule {
            Some(g) => {
                // A step per node, under the same index; the start is nowhere led to.
                for n in &g.nodes {
                    steps.push(match &n.kind {
                        Kind::Start => Step::Split { branches: Vec::new(), on_limit: OnLimit::Wait },
                        Kind::Model { credential_id, model } => Step::Model {
                            choice: Choice { credential: Some(*credential_id), model: model.clone() },
                            fail: g.target(&n.id, "fail"),
                            limit: g.target(&n.id, "limit"),
                        },
                        Kind::Split { weights, on_limit } => {
                            let branches = weights
                                .iter()
                                .enumerate()
                                .filter_map(|(b, w)| {
                                    let to = g.target(&n.id, &b.to_string())?;
                                    Some((to, g.nodes[to].id.as_str(), *w))
                                })
                                .collect();
                            Step::Split { branches: order(key, &n.id, branches), on_limit: *on_limit }
                        }
                        Kind::Router { routes, min_probability, on_limit, .. } => Step::Split {
                            branches: ranked(g, &n.id, routes.len(), *min_probability, decided.get(&n.id)),
                            on_limit: *on_limit,
                        },
                    });
                }
                g.start()?
            }
            None => {
                steps.push(Step::Model { choice: own, fail: None, limit: None });
                0
            }
        };
        let rest = steps.len()..steps.len() + fallbacks.len();
        steps.extend(fallbacks.into_iter().map(|choice| Step::Model { choice, fail: None, limit: None }));
        let failed = vec![false; steps.len()];
        let mut l =
            Self { steps, fallbacks: rest.collect(), failed, passed: Vec::new(), splits: Vec::new(), active: 0 };
        let mut through = Vec::new();
        l.active = l.arrive(start, &l.failed, &mut through)?;
        l.splits = through;
        Some(l)
    }

    /// The models of an agent for the session (or other piece of work) `key`. `state` is
    /// what the routers of its rule read to decide (see [`route`]).
    pub async fn load(st: &AppState, agent: &AgentRow, key: Uuid, state: serde_json::Value) -> Result<Self, RunError> {
        let rule: Option<serde_json::Value> = match agent.model_rule_id {
            Some(id) => sqlx::query_scalar("SELECT graph FROM model_rules WHERE id = $1")
                .bind(id)
                .fetch_optional(&st.db)
                .await
                .map_err(super::re)?,
            None => None,
        };
        let rule: Option<Graph> = rule.map(serde_json::from_value).transpose().map_err(super::re)?;
        let own = Choice { credential: agent.credential_id, model: agent.model.clone() };
        let fallbacks: Vec<Choice> = agent
            .harness()
            .fallbacks
            .into_iter()
            .map(|f| Choice { credential: Some(f.credential_id), model: f.model })
            .collect();
        let decided = match &rule {
            Some(g) => route::decide(st, Some(agent.id), g, &state).await,
            None => Decisions::new(),
        };
        Ok(Self::new(rule.as_ref(), &decided, own.clone(), fallbacks.clone(), key)
            .or_else(|| Self::new(None, &decided, own, fallbacks, key))
            .expect("an agent has a model"))
    }

    /// The models of a rule alone, for work no agent does. None when it leads to no model.
    /// `state` is what its routers read.
    pub async fn of_rule(
        st: &AppState,
        graph: serde_json::Value,
        key: Uuid,
        state: serde_json::Value,
    ) -> Option<Self> {
        let g: Graph = serde_json::from_value(graph).ok()?;
        let decided = route::decide(st, None, &g, &state).await;
        Self::new(Some(&g), &decided, Choice { credential: None, model: String::new() }, Vec::new(), key)
    }

    /// One model alone.
    pub fn of_model(choice: Choice) -> Self {
        Self::new(None, &Decisions::new(), choice, Vec::new(), Uuid::nil()).expect("one model")
    }

    fn choice(&self, i: usize) -> &Choice {
        match &self.steps[i] {
            Step::Model { choice, .. } => choice,
            Step::Split { .. } => unreachable!("only models are used"),
        }
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn current(&self) -> &Choice {
        self.choice(self.active)
    }

    pub fn at(&self, i: usize) -> &Choice {
        self.choice(i)
    }

    /// Rule out a model: `i`, and wherever else the rule has the same one.
    fn rule_out(&self, out: &mut [bool], i: usize) {
        for (k, s) in self.steps.iter().enumerate() {
            if matches!(s, Step::Model { choice, .. } if choice == self.choice(i)) {
                out[k] = true;
            }
        }
    }

    /// The model a wire to `at` leads to, other than those ruled `out`. Adds the splits on
    /// the way to `through`.
    fn arrive(&self, at: usize, out: &[bool], through: &mut Vec<usize>) -> Option<usize> {
        match &self.steps[at] {
            Step::Model { .. } => (!out[at]).then_some(at),
            // Round in a circle without a model on it.
            Step::Split { .. } if through.contains(&at) => None,
            Step::Split { branches, .. } => {
                through.push(at);
                let found = branches.iter().find_map(|b| self.arrive(*b, out, through));
                if found.is_none() {
                    through.pop();
                }
                found
            }
        }
    }

    /// Where a run goes from the model `from`, which it reached `through` some splits, and
    /// the splits on the way there.
    fn next(&self, from: usize, through: &[usize], why: Why, out: &[bool]) -> Option<(usize, Vec<usize>)> {
        // Along the wires, past models ruled out already.
        let (mut at, mut seen) = (from, vec![from]);
        while let Step::Model { fail, limit, .. } = &self.steps[at] {
            let Some(to) = (if why == Why::Failed { *fail } else { *limit }) else { break };
            let mut path = Vec::new();
            if let Some(i) = self.arrive(to, out, &mut path) {
                // It still came through the splits before.
                let before = through.iter().filter(|s| !path.contains(s)).copied().collect::<Vec<_>>();
                return Some((i, [before, path].concat()));
            }
            if seen.contains(&to) {
                break;
            }
            seen.push(to);
            at = to;
        }
        // No wire: another branch of a split it came through takes over.
        for (n, s) in through.iter().enumerate().rev() {
            let Step::Split { branches, on_limit } = &self.steps[*s] else { continue };
            if why == Why::Full && *on_limit == OnLimit::Wait {
                continue;
            }
            let mut path = vec![*s];
            if let Some(i) = branches.iter().find_map(|b| self.arrive(*b, out, &mut path)) {
                return Some((i, [&through[..n], &path].concat()));
            }
        }
        if why == Why::Full {
            return None;
        }
        self.passed.iter().chain(&self.fallbacks).find(|i| !out[**i]).map(|i| (*i, Vec::new()))
    }

    fn go(&mut self, to: usize, splits: Vec<usize>) {
        self.passed.retain(|i| *i != to);
        self.active = to;
        self.splits = splits;
    }

    /// The model in use failed: go on with the next. False when none is left.
    pub fn fail(&mut self) -> bool {
        let mut failed = std::mem::take(&mut self.failed);
        self.rule_out(&mut failed, self.active);
        self.failed = failed;
        match self.next(self.active, &self.splits, Why::Failed, &self.failed) {
            Some((i, splits)) => {
                self.go(i, splits);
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

    /// The models to try for room, in order: the one in use, then along the `limit` wires.
    fn at_limit(&self, out: &[bool]) -> Vec<(usize, Vec<usize>)> {
        let mut out = out.to_vec();
        let mut list = Vec::new();
        let mut at = Some((self.active, self.splits.clone()));
        while let Some((i, splits)) = at {
            self.rule_out(&mut out, i);
            at = self.next(i, &splits, Why::Full, &out);
            list.push((i, splits));
        }
        list
    }

    /// Get room for a call of about `tokens`, on the model in use or on one the rule leads
    /// to when that one is full, which is in use from then on. When all of those are full
    /// the call waits for whichever has room first, and a wait that takes too long counts
    /// as a failure. `waiting` is called when the call has to wait. None for a model
    /// without a provider, which has no limits.
    pub async fn enter(
        &mut self,
        st: &AppState,
        tokens: u64,
        waiting: impl Fn(&Busy),
    ) -> Result<Option<Permit>, RunError> {
        let mut out = self.failed.clone();
        let mut first = None;
        loop {
            let list = self.at_limit(&out);
            let mut got = None;
            let mut busy = None;
            for (n, (i, _)) in list.iter().enumerate() {
                match room(st, self.choice(*i), tokens, Some(Duration::ZERO)).await {
                    Ok(p) => {
                        got = Some((n, p));
                        break;
                    }
                    Err(b) => busy = busy.or(Some(b)),
                }
            }
            if let (None, Some(b)) = (&got, busy) {
                waiting(&b);
                first.get_or_insert(b);
                let all = list.iter().enumerate().map(|(n, (i, _))| {
                    let room = room(st, self.choice(*i), tokens, None);
                    Box::pin(async move { room.await.map(|p| (n, p)) })
                });
                got = futures::future::select_ok(all).await.ok().map(|(p, _)| p);
            }
            for (n, (i, _)) in list.iter().enumerate() {
                if got.as_ref().is_none_or(|g| g.0 != n) && !self.passed.contains(i) {
                    self.passed.push(*i);
                }
            }
            if let Some((n, permit)) = got {
                let (i, splits) = list.into_iter().nth(n).expect("one of the list");
                self.go(i, splits);
                return Ok(permit);
            }
            for (i, _) in &list {
                self.rule_out(&mut out, *i);
            }
            match self.next(self.active, &self.splits, Why::Failed, &out) {
                Some((i, splits)) => self.go(i, splits),
                None => return Err(RunError(first.map(|b| b.to_string()).unwrap_or_default())),
            }
        }
    }
}

async fn room(st: &AppState, choice: &Choice, tokens: u64, at_most: Option<Duration>) -> Result<Option<Permit>, Busy> {
    match choice.credential {
        Some(c) => throttle::enter(st, c, tokens, at_most).await.map(Some),
        None => Ok(None),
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
    let mut state = route::request(&prompt);
    state["task"] = system.into();
    let mut lineup = Lineup::load(st, agent, key, state).await.map_err(|e| e.0)?;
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
            options: Default::default(),
        };
        match provider.complete(req).await {
            Ok((content, _, usage)) => {
                if let Some(p) = &permit {
                    p.settle(&usage);
                }
                super::add_usage(st, None, agent.id, (credential, &model), &usage, None).await;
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
    use super::super::rule_graph::tests::{graph, routed, router};
    use super::*;

    fn c(model: &str) -> Choice {
        Choice { credential: Some(Uuid::nil()), model: model.into() }
    }

    fn lineup(g: &Graph, fallbacks: &[&str], key: u128) -> Lineup {
        let fallbacks = fallbacks.iter().map(|m| c(m)).collect();
        Lineup::new(Some(g), &Decisions::new(), c("own"), fallbacks, Uuid::from_u128(key)).unwrap()
    }

    /// The models of a run whose router `r` said this.
    fn decided(g: &Graph, probabilities: Option<&[f64]>) -> Lineup {
        let d = probabilities.map(|p| ("r".to_string(), p.to_vec())).into_iter().collect();
        Lineup::new(Some(g), &d, c("own"), vec![c("f")], Uuid::nil()).unwrap()
    }

    /// The models tried when each one fails.
    fn failing(mut l: Lineup) -> Vec<String> {
        let mut tried = vec![l.current().model.clone()];
        while l.fail() {
            tried.push(l.current().model.clone());
        }
        tried
    }

    fn full(l: &Lineup) -> Vec<&str> {
        l.at_limit(&l.failed).iter().map(|(i, _)| l.choice(*i).model.as_str()).collect()
    }

    #[test]
    fn failures_follow_the_wires_then_the_fallbacks() {
        let g = graph(&["a", "b", "x"], &[], &["start.out>a", "a.fail>b", "a.limit>x"]);
        assert_eq!(failing(lineup(&g, &["f", "a"], 0)), ["a", "b", "f"]);
        // Round in a circle: each once.
        let g = graph(&["a", "b"], &[], &["start.out>a", "a.fail>b", "b.fail>a"]);
        assert_eq!(failing(lineup(&g, &[], 0)), ["a", "b"]);
        // Without a rule.
        let own = Lineup::new(None, &Decisions::new(), c("own"), vec![c("f")], Uuid::nil()).unwrap();
        assert_eq!(failing(own), ["own", "f"]);
    }

    #[test]
    fn a_full_model_follows_its_own_wire_or_waits() {
        let wires = ["start.out>a", "a.fail>b", "a.limit>x", "x.limit>y", "y.limit>a"];
        let g = graph(&["a", "b", "x", "y"], &[], &wires);
        assert_eq!(full(&lineup(&g, &["f"], 0)), ["a", "x", "y"]);
        let g = graph(&["a", "b"], &[], &["start.out>a", "a.fail>b"]);
        assert_eq!(full(&lineup(&g, &["f"], 0)), ["a"]);
    }

    #[test]
    fn a_model_that_was_only_full_is_tried_before_giving_up() {
        let g = graph(&["a", "b"], &[], &["start.out>a", "a.limit>b"]);
        let mut l = lineup(&g, &["f"], 0);
        l.passed.push(l.active);
        let b = g.index("b").unwrap();
        l.go(b, Vec::new());
        assert!(l.fail());
        assert_eq!(l.current().model, "a");
        assert!(l.fail());
        assert_eq!(l.current().model, "f");
        assert!(!l.fail());
    }

    #[test]
    fn a_split_follows_weights_and_keeps_a_conversation_on_its_branch() {
        let split: [(&str, &[u32], OnLimit); 1] = [("s", &[3, 1], OnLimit::Next)];
        let g = graph(&["a", "b"], &split, &["start.out>s", "s.0>a", "s.1>b"]);
        let mut on_a = 0;
        for key in 0..4_000 {
            let l = lineup(&g, &[], key);
            assert_eq!(l.current(), lineup(&g, &[], key).current());
            on_a += u32::from(l.current().model == "a");
        }
        // Three quarters of 4,000, give or take.
        assert!((2_880..=3_120).contains(&on_a), "{on_a}");
        // A branch nothing is connected to gets none.
        let g = graph(&["a", "b"], &split, &["start.out>s", "s.1>b"]);
        assert!((0..100).all(|k| lineup(&g, &[], k).current().model == "b"));
    }

    #[test]
    fn the_other_branches_take_over() {
        for (on_limit, tried_when_full) in [(OnLimit::Next, 2), (OnLimit::Wait, 1)] {
            let g =
                graph(&["a", "b", "c"], &[("s", &[1, 1], on_limit)], &["start.out>s", "s.0>a", "s.1>b", "a.fail>c"]);
            for key in 0..20 {
                let l = lineup(&g, &["f"], key);
                assert_eq!(full(&l).len(), tried_when_full);
                let first = l.current().model.clone();
                let expected: &[&str] = if first == "a" { &["a", "c", "b", "f"] } else { &["b", "a", "c", "f"] };
                assert_eq!(failing(l), expected);
            }
        }
    }

    #[test]
    fn splits_can_follow_one_another_and_go_round() {
        let g = graph(
            &["a", "b", "c"],
            &[("s", &[1, 1], OnLimit::Next), ("t", &[1, 1], OnLimit::Next)],
            &["start.out>s", "s.0>a", "s.1>t", "t.0>b", "t.1>c", "a.fail>s", "b.fail>t"],
        );
        for key in 0..50 {
            let mut all = failing(lineup(&g, &[], key));
            all.sort();
            assert_eq!(all, ["a", "b", "c"]);
        }
        // Splits that lead only to each other lead nowhere.
        let one: &[u32] = &[1];
        let g = graph(&[], &[("s", one, OnLimit::Next), ("t", one, OnLimit::Next)], &["start.out>s", "s.0>t", "t.0>s"]);
        assert!(Lineup::new(Some(&g), &Decisions::new(), c("own"), Vec::new(), Uuid::nil()).is_none());
    }

    #[test]
    fn a_router_takes_the_likeliest_route() {
        let wires = ["start.out>r", "r.0>a", "r.1>b", "r.2>c", "r.else>x"];
        let g = routed(&["a", "b", "c", "x"], router(&["1", "2", "3"], 0.5, OnLimit::Next), &wires);
        // The others take over by how likely they are, then `else`, then the fallbacks.
        assert_eq!(failing(decided(&g, Some(&[0.1, 0.7, 0.2]))), ["b", "c", "a", "x", "f"]);
        // Not likely enough, or no answer: `else` first.
        assert_eq!(failing(decided(&g, Some(&[0.3, 0.45, 0.25]))), ["x", "b", "a", "c", "f"]);
        assert_eq!(failing(decided(&g, None)), ["x", "a", "b", "c", "f"]);
    }

    #[test]
    fn a_router_does_without_the_wires_that_are_missing() {
        let none = |min| router(&["1", "2"], min, OnLimit::Next);
        // No `else`: the likeliest route after all.
        let g = routed(&["a", "b"], none(0.9), &["start.out>r", "r.0>a", "r.1>b"]);
        assert_eq!(failing(decided(&g, Some(&[0.4, 0.6]))), ["b", "a", "f"]);
        assert_eq!(failing(decided(&g, None)), ["a", "b", "f"]);
        // The likeliest route leads nowhere: `else`, not the next best.
        let g = routed(&["a", "x"], none(0.0), &["start.out>r", "r.0>a", "r.else>x"]);
        assert_eq!(failing(decided(&g, Some(&[0.2, 0.8]))), ["x", "a", "f"]);
        assert_eq!(failing(decided(&g, Some(&[0.8, 0.2]))), ["a", "x", "f"]);
    }

    #[test]
    fn a_route_at_its_limit_gives_way_or_waits() {
        for (on_limit, tried) in [(OnLimit::Next, &["b", "a"][..]), (OnLimit::Wait, &["b"][..])] {
            let g = routed(&["a", "b"], router(&["1", "2"], 0.0, on_limit), &["start.out>r", "r.0>a", "r.1>b"]);
            assert_eq!(full(&decided(&g, Some(&[0.1, 0.9]))), tried);
        }
    }

    #[test]
    fn the_same_model_twice_fails_once() {
        let mut g = graph(&["a", "b", "again"], &[], &["start.out>a", "a.fail>again", "again.fail>b"]);
        let Kind::Model { model, .. } = &mut g.nodes[3].kind else { unreachable!() };
        *model = "a".into();
        assert_eq!(failing(lineup(&g, &[], 0)), ["a", "b"]);
    }
}
