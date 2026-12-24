//! Limits on the use of each provider, set by the organization's admins
//! (`provider_credentials.use_limits`): requests and tokens per minute, requests per day,
//! and calls running at the same time. A call over a limit waits its turn, first come
//! first served, for at most the provider's longest wait.
//!
//! The minute and the running calls are counted in memory (the control plane is a single
//! instance); the day is counted from `provider_usage`. A permit is held only while the
//! model answers, never while tools run, so runs that wait for each other cannot lock up.
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};
use uuid::Uuid;

/// How long a call waits for room when the provider sets no longest wait. Several minutes,
/// so that work started all at once queues up instead of failing.
pub const DEFAULT_MAX_WAIT_SECS: u32 = 300;
const MINUTE: Duration = Duration::from_secs(60);

/// What one provider may be used for; unset fields have no limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests_per_minute: Option<u32>,
    /// Input plus output tokens, those read from the prompt cache included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_minute: Option<u64>,
    /// Over the last 24 hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests_per_day: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u32>,
    /// Longest a call waits for room before the run moves on or fails; 0 never waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_wait_secs: Option<u32>,
}

impl UseLimits {
    pub fn from_json(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }

    pub fn validate(&self) -> Result<(), String> {
        let zero = self.requests_per_minute == Some(0)
            || self.tokens_per_minute == Some(0)
            || self.requests_per_day == Some(0)
            || self.max_concurrent == Some(0);
        if zero {
            return Err("provider limits must be above zero (leave them empty for no limit)".into());
        }
        if self.max_wait_secs.is_some_and(|w| w > 3_600) {
            return Err("the longest wait must be at most 3,600 seconds".into());
        }
        Ok(())
    }

    fn max_wait(&self) -> Duration {
        Duration::from_secs(self.max_wait_secs.unwrap_or(DEFAULT_MAX_WAIT_SECS).into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Requests(u32),
    Tokens(u64),
    Day(u32),
    Concurrent(u32),
}

/// The provider had no room for a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Busy {
    pub provider: String,
    which: Which,
}

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self.which {
            Which::Requests(n) => format!("{n} requests per minute"),
            Which::Tokens(n) => format!("{n} tokens per minute"),
            Which::Day(n) => format!("{n} requests per day"),
            Which::Concurrent(1) => "1 request at a time".into(),
            Which::Concurrent(n) => format!("{n} requests at the same time"),
        };
        write!(f, "{} is at its limit of {what} (Providers › Limits)", self.provider)
    }
}

/// A call of the last minute.
struct Call {
    id: u64,
    at: Instant,
    tokens: u64,
}

#[derive(Default)]
struct State {
    limits: UseLimits,
    running: u32,
    /// Calls started in the last minute, oldest first.
    calls: VecDeque<Call>,
    /// Calls waiting for room, first come first.
    queue: VecDeque<u64>,
    /// What the first in the queue waits for.
    full: Option<Which>,
    next_id: u64,
}

impl State {
    fn forget_old(&mut self, now: Instant) {
        while self.calls.front().is_some_and(|c| now.duration_since(c.at) >= MINUTE) {
            self.calls.pop_front();
        }
    }

    fn minute_tokens(&self) -> u64 {
        self.calls.iter().map(|c| c.tokens).sum()
    }

    /// The limit that has no room for a call of `tokens` now, and when it will by itself
    /// (None: when another call ends). `today` counts the day's finished calls.
    fn blocked(&self, tokens: u64, today: u64, now: Instant) -> Option<(Which, Option<Duration>)> {
        let l = &self.limits;
        if let Some(max) = l.requests_per_day.filter(|m| today + u64::from(self.running) >= u64::from(*m)) {
            return Some((Which::Day(max), None));
        }
        if let Some(max) = l.max_concurrent.filter(|m| self.running >= *m) {
            return Some((Which::Concurrent(max), None));
        }
        let leaves = |c: &Call| (c.at + MINUTE).saturating_duration_since(now);
        if let Some(max) = l.requests_per_minute {
            if let Some(over) = self.calls.len().checked_sub(max as usize) {
                return Some((Which::Requests(max), Some(leaves(&self.calls[over]))));
            }
        }
        if let Some(max) = l.tokens_per_minute {
            let mut used = self.minute_tokens();
            // A call larger than the whole limit goes through alone, or it never would.
            if used > 0 && used + tokens > max {
                let mut when = Duration::ZERO;
                for c in &self.calls {
                    when = leaves(c);
                    used -= c.tokens;
                    if used == 0 || used + tokens <= max {
                        break;
                    }
                }
                return Some((Which::Tokens(max), Some(when)));
            }
        }
        None
    }

    /// Start the call `id` when it is first in the queue and there is room.
    fn admit(&mut self, id: u64, tokens: u64, today: u64, now: Instant) -> Result<(), (Which, Option<Duration>)> {
        self.forget_old(now);
        let blocked = self.blocked(tokens, today, now);
        // A used-up day refuses at once, wherever the call is in the queue.
        if let Some(b @ (Which::Day(_), _)) = blocked {
            return Err(b);
        }
        if self.queue.front() != Some(&id) {
            let which = blocked.map(|b| b.0).or(self.full).unwrap_or(Which::Concurrent(self.running.max(1)));
            return Err((which, None));
        }
        if let Some(b) = blocked {
            self.full = Some(b.0);
            return Err(b);
        }
        self.queue.pop_front();
        self.full = None;
        self.running += 1;
        self.calls.push_back(Call { id, at: now, tokens });
        Ok(())
    }
}

#[derive(Default)]
struct Gate {
    state: Mutex<State>,
    /// Signalled when room may have opened up: a call ended, the queue moved, or the
    /// limits changed.
    changed: Notify,
}

/// The use of every provider since the server started.
#[derive(Default)]
pub struct Throttle(Mutex<HashMap<Uuid, Arc<Gate>>>);

impl Throttle {
    fn gate(&self, provider: Uuid) -> Arc<Gate> {
        self.0.lock().expect("lock").entry(provider).or_default().clone()
    }

    /// New limits also reach the calls already waiting.
    pub fn set_limits(&self, provider: Uuid, limits: UseLimits) {
        let gate = self.gate(provider);
        gate.state.lock().expect("lock").limits = limits;
        gate.changed.notify_waiters();
    }

    pub fn forget(&self, provider: Uuid) {
        self.0.lock().expect("lock").remove(&provider);
    }

    /// How busy a provider is right now.
    pub fn load(&self, provider: Uuid) -> Value {
        let gate = self.gate(provider);
        let mut s = gate.state.lock().expect("lock");
        s.forget_old(Instant::now());
        json!({
            "running": s.running, "waiting": s.queue.len(),
            "minute_requests": s.calls.len(), "minute_tokens": s.minute_tokens(),
        })
    }
}

/// A place in the queue, given up when the call stops waiting.
struct Ticket<'a>(&'a Gate, u64);

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().expect("lock");
        let before = s.queue.len();
        s.queue.retain(|id| *id != self.1);
        let left = s.queue.len() != before;
        drop(s);
        if left {
            self.0.changed.notify_waiters();
        }
    }
}

/// Room for one call at a provider, given back when dropped.
pub struct Permit {
    gate: Arc<Gate>,
    id: u64,
}

impl Permit {
    /// Count the tokens the call really used instead of the estimate it started with.
    pub fn settle(&self, usage: &gx_llm::Usage) {
        let mut s = self.gate.state.lock().expect("lock");
        if let Some(c) = s.calls.iter_mut().find(|c| c.id == self.id) {
            c.tokens = usage.input_tokens + usage.output_tokens;
        }
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.gate.state.lock().expect("lock").running -= 1;
        self.gate.changed.notify_waiters();
    }
}

/// Wait in `gate`'s queue for room. `today` counts the day's finished calls, asked again
/// each time there may be room.
async fn wait<F: std::future::Future<Output = u64>>(
    gate: &Arc<Gate>,
    provider: &str,
    tokens: u64,
    longest: Duration,
    today: impl Fn() -> F,
) -> Result<Permit, Busy> {
    let id = {
        let mut s = gate.state.lock().expect("lock");
        s.next_id += 1;
        let id = s.next_id;
        s.queue.push_back(id);
        id
    };
    let _ticket = Ticket(gate, id);
    let deadline = Instant::now() + longest;
    loop {
        // Listening before looking, so a change in between is not missed.
        let changed = gate.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let today = today().await;
        let admitted = gate.state.lock().expect("lock").admit(id, tokens, today, Instant::now());
        let (which, after) = match admitted {
            Ok(()) => {
                // The next in the queue may fit too.
                gate.changed.notify_waiters();
                return Ok(Permit { gate: gate.clone(), id });
            }
            Err(b) => b,
        };
        let busy = Busy { provider: provider.to_string(), which };
        if matches!(which, Which::Day(_)) || Instant::now() >= deadline {
            return Err(busy);
        }
        let until = after.map_or(deadline, |d| deadline.min(Instant::now() + d));
        tokio::select! {
            _ = changed => {}
            _ = tokio::time::sleep_until(until) => {}
        }
    }
}

/// Room for a call of about `tokens` at a provider, once its limits allow it. Waits at
/// most the provider's longest wait, or `at_most` when that is shorter.
pub async fn enter(st: &AppState, provider: Uuid, tokens: u64, at_most: Option<Duration>) -> Result<Permit, Busy> {
    let row: Option<(String, Value)> =
        sqlx::query_as("SELECT name, use_limits FROM provider_credentials WHERE id = $1")
            .bind(provider)
            .fetch_optional(&st.db)
            .await
            .ok()
            .flatten();
    // Without a row the call itself says what is wrong.
    let (name, limits) = row.map(|(n, l)| (n, UseLimits::from_json(&l))).unwrap_or_default();
    let gate = st.runtime.throttle.gate(provider);
    let longest = at_most.map_or(limits.max_wait(), |m| m.min(limits.max_wait()));
    let daily = limits.requests_per_day.is_some();
    gate.state.lock().expect("lock").limits = limits;
    let today = || async move {
        if !daily {
            return 0;
        }
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM provider_usage WHERE credential_id = $1 AND at > now() - interval '1 day'",
        )
        .bind(provider)
        .fetch_one(&st.db)
        .await
        .map_or(0, |n| n as u64)
    };
    wait(&gate, &name, tokens, longest, today).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(limits: UseLimits) -> Arc<Gate> {
        let g = Gate::default();
        g.state.lock().unwrap().limits = limits;
        Arc::new(g)
    }

    async fn go(g: &Arc<Gate>, tokens: u64, secs: u64) -> Result<Permit, Busy> {
        wait(g, "P", tokens, Duration::from_secs(secs), || async { 0 }).await
    }

    fn usage(input_tokens: u64) -> gx_llm::Usage {
        gx_llm::Usage { input_tokens, ..Default::default() }
    }

    #[test]
    fn validates() {
        assert!(UseLimits::default().validate().is_ok());
        assert!(UseLimits { max_concurrent: Some(0), ..Default::default() }.validate().is_err());
        assert!(UseLimits { max_wait_secs: Some(0), ..Default::default() }.validate().is_ok());
        assert!(UseLimits { max_wait_secs: Some(3_601), ..Default::default() }.validate().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn without_limits_nothing_waits() {
        let g = gate(UseLimits::default());
        let mut held = Vec::new();
        for _ in 0..500 {
            held.push(go(&g, 1_000_000, 0).await.unwrap());
        }
        assert_eq!(g.state.lock().unwrap().running, 500);
        drop(held);
        assert_eq!(g.state.lock().unwrap().running, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_place_opens_when_a_call_ends() {
        let g = gate(UseLimits { max_concurrent: Some(1), ..Default::default() });
        let first = go(&g, 1, 0).await.unwrap();
        assert_eq!(go(&g, 1, 0).await.err().unwrap().which, Which::Concurrent(1));
        let g2 = g.clone();
        let second = tokio::spawn(async move { go(&g2, 1, 60).await.is_ok() });
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(!second.is_finished());
        drop(first);
        assert!(second.await.unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn requests_wait_for_the_minute_to_pass() {
        let g = gate(UseLimits { requests_per_minute: Some(2), ..Default::default() });
        let start = Instant::now();
        drop(go(&g, 1, 60).await.unwrap());
        tokio::time::sleep(Duration::from_secs(10)).await;
        drop(go(&g, 1, 60).await.unwrap());
        // The third takes the place of the first, a minute after it.
        drop(go(&g, 1, 90).await.unwrap());
        assert_eq!(start.elapsed().as_secs(), 60);
        // The fourth would need to wait for the second, 10 s later: 5 s are not enough.
        assert_eq!(go(&g, 1, 5).await.err().unwrap().which, Which::Requests(2));
        assert_eq!(start.elapsed().as_secs(), 65);
    }

    #[tokio::test(start_paused = true)]
    async fn tokens_count_as_used_and_a_large_call_goes_alone() {
        let g = gate(UseLimits { tokens_per_minute: Some(100), ..Default::default() });
        let p = go(&g, 90, 0).await.unwrap();
        assert!(go(&g, 20, 0).await.is_err());
        // It used less than the estimate.
        p.settle(&usage(10));
        drop(p);
        drop(go(&g, 20, 0).await.unwrap());
        // Larger than the whole limit: once the minute is empty.
        let start = Instant::now();
        assert!(go(&g, 500, 0).await.is_err());
        drop(go(&g, 500, 120).await.unwrap());
        assert_eq!(start.elapsed().as_secs(), 60);
    }

    #[tokio::test(start_paused = true)]
    async fn first_come_first_served() {
        let g = gate(UseLimits { tokens_per_minute: Some(100), ..Default::default() });
        drop(go(&g, 60, 0).await.unwrap());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for (name, tokens) in [("large", 80), ("small", 10)] {
            let (g, tx) = (g.clone(), tx.clone());
            tokio::spawn(async move {
                drop(go(&g, tokens, 300).await.unwrap());
                tx.send(name).unwrap();
            });
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        // The small one would fit now, but does not push past the large one.
        assert!(go(&g, 1, 0).await.is_err());
        assert_eq!((rx.recv().await, rx.recv().await), (Some("large"), Some("small")));
    }

    #[tokio::test(start_paused = true)]
    async fn who_stops_waiting_leaves_the_queue() {
        let g = gate(UseLimits { max_concurrent: Some(1), ..Default::default() });
        let first = go(&g, 1, 0).await.unwrap();
        let g2 = g.clone();
        let gone = tokio::spawn(async move { go(&g2, 1, 600).await.is_ok() });
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(g.state.lock().unwrap().queue.len(), 1);
        gone.abort();
        let _ = gone.await;
        assert_eq!(g.state.lock().unwrap().queue.len(), 0);
        drop(first);
        assert!(go(&g, 1, 0).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_used_up_day_does_not_wait() {
        let g = gate(UseLimits { requests_per_day: Some(10), ..Default::default() });
        let start = Instant::now();
        let r = wait(&g, "P", 1, Duration::from_secs(60), || async { 10 }).await;
        assert_eq!(r.err().unwrap().to_string(), "P is at its limit of 10 requests per day (Providers › Limits)");
        assert_eq!(start.elapsed(), Duration::ZERO);
        // Calls still running count toward the day.
        let p = wait(&g, "P", 1, Duration::ZERO, || async { 9 }).await.unwrap();
        assert!(wait(&g, "P", 1, Duration::ZERO, || async { 9 }).await.is_err());
        drop(p);
    }

    #[tokio::test(start_paused = true)]
    async fn raised_limits_reach_those_waiting() {
        let t = Throttle::default();
        let id = Uuid::new_v4();
        t.set_limits(id, UseLimits { max_concurrent: Some(1), ..Default::default() });
        let g = t.gate(id);
        let _first = go(&g, 1, 0).await.unwrap();
        let g2 = g.clone();
        let second = tokio::spawn(async move { go(&g2, 1, 600).await.map(|_| Instant::now()).is_ok() });
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(t.load(id)["waiting"], 1);
        t.set_limits(id, UseLimits { max_concurrent: Some(2), ..Default::default() });
        assert!(second.await.unwrap());
    }
}
