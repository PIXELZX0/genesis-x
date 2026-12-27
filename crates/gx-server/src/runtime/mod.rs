//! Agent runtime: a Postgres-backed task queue and the model <-> tool loop.
//!
//! Every way of running an agent (chat, task, schedule, webhook, API) appends a user
//! message to a session and enqueues a task; workers claim tasks with
//! `FOR UPDATE SKIP LOCKED` and run the session until the model stops calling tools.
pub mod approvals;
pub mod artifacts;
pub mod compact;
pub mod context;
pub mod delegate;
pub mod device;
pub mod email;
pub mod evals;
pub mod harness;
pub mod history;
pub mod hooks;
pub mod human;
pub mod inbox;
pub mod limits;
pub mod mcp;
pub mod memory;
pub mod message;
pub mod models;
pub mod plan;
pub mod plugin_hooks;
pub mod plugins;
pub mod policy;
pub mod prompt;
pub mod review;
pub mod rooms;
pub mod route;
pub mod rule_graph;
pub mod schedules;
pub mod script;
pub mod skill_review;
pub mod skills;
pub mod squeeze;
pub mod steer;
pub mod storage;
pub mod throttle;
pub mod tools;
pub mod vault;
pub mod user_browser;
pub mod widgets;

use crate::{error::ApiResult, state::AppState};
use futures::StreamExt;
use gx_llm::{
    ChatRequest, ContentBlock, Message, Provider, ProviderKind, Role, StopReason, StreamEvent, ToolResultPart,
};
use policy::Verdict;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::Duration,
};
use tokio::sync::{broadcast, Notify, OwnedSemaphorePermit, Semaphore};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

pub(crate) const MAX_TOKENS: u32 = 64_000;

/// Postgres `text` and `jsonb` refuse NUL (`\u0000`), which tool output such as
/// `cat` of a binary file carries: it becomes U+FFFD before anything is stored.
pub(crate) fn pg_text(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains('\0') {
        s.replace('\0', "\u{FFFD}").into()
    } else {
        s.into()
    }
}

/// [`pg_text`] for every string, keys included, of a value bound as `jsonb`.
pub(crate) fn pg_json<T: serde::Serialize + ?Sized>(v: &T) -> serde_json::Result<Value> {
    fn scrub(v: Value) -> Value {
        match v {
            Value::String(s) if s.contains('\0') => Value::String(pg_text(&s).into_owned()),
            Value::Array(a) => Value::Array(a.into_iter().map(scrub).collect()),
            Value::Object(o) => {
                Value::Object(o.into_iter().map(|(k, v)| (pg_text(&k).into_owned(), scrub(v))).collect())
            }
            v => v,
        }
    }
    serde_json::to_value(v).map(scrub)
}

#[derive(Default)]
pub struct Runtime {
    events: Mutex<HashMap<Uuid, broadcast::Sender<Value>>>,
    cancels: Mutex<HashMap<Uuid, CancellationToken>>,
    /// Subagents running per parent session.
    delegates: Mutex<HashMap<Uuid, usize>>,
    /// Stops the current step (model response or tool calls) of a running session,
    /// for a message that interrupts it.
    steps: Mutex<HashMap<Uuid, CancellationToken>>,
    /// Use of each provider, held to the limits set for it.
    pub throttle: throttle::Throttle,
    /// The worker slot of each run (subagents run in their parent's).
    slots: Mutex<HashMap<Uuid, OwnedSemaphorePermit>>,
    /// The `model_wait` event of each session whose run waits for room at a provider.
    waits: Mutex<HashMap<Uuid, Value>>,
    wake: Notify,
    /// The server is stopping: each run stops at its next step, to go on after the restart.
    drain: CancellationToken,
    /// No time left to wait: give up the model response and tool calls in flight.
    cut: CancellationToken,
    /// Runs and subagent runs still going.
    runs: TaskTracker,
    /// Delegate calls (session, call id) whose subagent stopped for the restart: they
    /// get no result now, so the call is made again (and goes on) afterwards.
    parked: Mutex<HashSet<(Uuid, String)>>,
    /// The delegate calls of each session's turn, while they run.
    turns: Mutex<HashMap<Uuid, std::sync::Arc<delegate::Turn>>>,
    /// Wakes the runs that wait for a subagent: a result or a message is there.
    reports: Notify,
}

impl Runtime {
    pub fn subscribe(&self, session: Uuid) -> broadcast::Receiver<Value> {
        self.events.lock().expect("lock").entry(session).or_insert_with(|| broadcast::channel(1024).0).subscribe()
    }

    pub fn emit(&self, session: Uuid, ev: Value) {
        let mut g = self.events.lock().expect("lock");
        if let Some(tx) = g.get(&session) {
            if tx.send(ev).is_err() {
                // Nobody listening any more.
                g.remove(&session);
            }
        }
    }

    /// What a session's run waits for, for those who open it after the wait began.
    pub fn waiting(&self, session: Uuid) -> Option<Value> {
        self.waits.lock().expect("lock").get(&session).cloned()
    }

    /// Interrupt the current step of a running session; false when none runs.
    pub fn interrupt(&self, session: Uuid) -> bool {
        match self.steps.lock().expect("lock").get(&session) {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }

    /// A token for the next step of a run: cancelled by Stop and by an interrupt.
    fn step(&self, session: Uuid, run: &CancellationToken) -> CancellationToken {
        let t = run.child_token();
        self.steps.lock().expect("lock").insert(session, t.clone());
        t
    }

    pub fn cancel(&self, session: Uuid) -> bool {
        match self.cancels.lock().expect("lock").get(&session) {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub id: Uuid,
    pub org_id: Uuid,
    pub kind: String,
    pub title: String,
    pub status: String,
}

/// Append a user message and queue the session for a run.
pub async fn submit(st: &AppState, session: Uuid, content: Vec<ContentBlock>) -> ApiResult<()> {
    let text: String = content
        .iter()
        .filter_map(|c| match c {
            // A reply's quote or a forwarded message does not name the session.
            ContentBlock::Text { text } if !crate::api::chat::is_framing(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let mut tx = st.db.begin().await?;
    let msg_id: (i64,) =
        sqlx::query_as("INSERT INTO messages (session_id, role, content) VALUES ($1, 'user', $2) RETURNING id")
            .bind(session)
            .bind(pg_json(&content).map_err(anyhow::Error::from)?)
            .fetch_one(&mut *tx)
            .await?;
    let mut title: String = text.lines().next().unwrap_or("").chars().take(80).collect();
    if title.trim().is_empty() {
        if let Some(f) = content.iter().find_map(|c| match c {
            ContentBlock::Text { text } if text.starts_with("<forwarded ") => Some(text),
            _ => None,
        }) {
            title = f.lines().nth(1).unwrap_or("").chars().take(80).collect();
        }
    }
    if title.trim().is_empty() {
        // A message with only files is named after the first.
        if let Some(ContentBlock::File { name, .. }) = content.iter().find(|c| matches!(c, ContentBlock::File { .. })) {
            title = name.chars().take(80).collect();
        }
    }
    sqlx::query(
        "UPDATE sessions SET status = 'queued', error = NULL, updated_at = now(),
                title = CASE WHEN title = '' THEN $2 ELSE title END WHERE id = $1",
    )
    .bind(session)
    .bind(title)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO tasks (id, session_id) VALUES ($1, $2)")
        .bind(Uuid::new_v4())
        .bind(session)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    st.runtime
        .emit(session, json!({ "type": "message", "message": { "id": msg_id.0, "role": "user", "content": content } }));
    st.runtime.emit(session, json!({ "type": "status", "status": "queued" }));
    st.runtime.wake.notify_one();
    Ok(())
}

/// Stop a session: cancel its run, or drop it from the queue and deny what waits for
/// approval. Messages it had not read yet are kept for the next run.
pub async fn stop(st: &AppState, session: Uuid, by: Option<Uuid>) -> ApiResult<()> {
    let status: String =
        sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1").bind(session).fetch_one(&st.db).await?;
    let running = st.runtime.cancel(session);
    // Queued but not started: drop the task.
    sqlx::query("UPDATE tasks SET status = 'cancelled' WHERE session_id = $1 AND status = 'queued'")
        .bind(session)
        .execute(&st.db)
        .await?;
    delegate::stop_all(st, session).await;
    let denied = approvals::deny_pending(st, session, by, "Cancelled.").await?;
    if !running {
        sqlx::query(
            "UPDATE sessions SET status = 'idle' WHERE id = $1 AND (status = 'queued' OR ($2 AND status = 'waiting'))",
        )
        .bind(session)
        .bind(denied > 0 || status == "waiting")
        .execute(&st.db)
        .await?;
        st.runtime.emit(session, json!({ "type": "status", "status": "idle" }));
        // Subagents a restart left waiting for this run.
        sqlx::query("UPDATE sessions SET status = 'idle' WHERE parent_session_id = $1 AND kind = 'delegate' AND status = 'queued'")
            .bind(session)
            .execute(&st.db)
            .await?;
        steer::park(st, session).await?;
        message::flush(st, session).await;
    }
    Ok(())
}

/// Queue a run of a session without a new message (to resume it), unless one is
/// queued or running already.
pub async fn enqueue(st: &AppState, session: Uuid) -> anyhow::Result<()> {
    let mut tx = st.db.begin().await?;
    let busy: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE session_id = $1 AND (status = 'queued' OR (status = 'running' AND lease_until >= now())))",
    )
    .bind(session)
    .fetch_one(&mut *tx)
    .await?;
    if !busy {
        sqlx::query("INSERT INTO tasks (id, session_id) VALUES ($1, $2)")
            .bind(Uuid::new_v4())
            .bind(session)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE sessions SET status = 'queued', error = NULL, updated_at = now() WHERE id = $1")
        .bind(session)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    st.runtime.emit(session, json!({ "type": "status", "status": "queued" }));
    st.runtime.wake.notify_one();
    Ok(())
}

/// Create a session for a non-chat trigger and submit its prompt.
pub async fn start_session(
    st: &AppState,
    agent: Uuid,
    org: Uuid,
    kind: &str,
    by: Option<Uuid>,
    prompt: &str,
) -> ApiResult<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO sessions (id, agent_id, org_id, kind, created_by) VALUES ($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(agent)
        .bind(org)
        .bind(kind)
        .bind(by)
        .execute(&st.db)
        .await?;
    submit(st, id, vec![ContentBlock::Text { text: prompt.to_string() }]).await?;
    Ok(id)
}

/// Before the server stops: let each run finish the step it is on, then leave it queued
/// for the next process. After `grace`, or when `hurry` resolves, what is still in flight
/// is given up.
pub async fn drain(st: &AppState, grace: Duration, hurry: impl std::future::Future<Output = ()>) {
    let rt = &st.runtime;
    rt.drain.cancel();
    rt.runs.close();
    if !rt.runs.is_empty() {
        tracing::info!("waiting up to {}s for {} agent run(s) to finish their step", grace.as_secs(), rt.runs.len());
    }
    tokio::select! {
        _ = rt.runs.wait() => return,
        _ = tokio::time::sleep(grace) => {}
        _ = hurry => {}
    }
    rt.cut.cancel();
    if tokio::time::timeout(Duration::from_secs(10), rt.runs.wait()).await.is_err() {
        tracing::warn!("{} agent run(s) did not stop in time; they go on from their last saved step", rt.runs.len());
    }
}

/// On start: take up what the previous process left running. It stopped without draining
/// (it crashed or was killed), so nothing waits for its leases to expire.
pub async fn recover(st: &AppState) -> anyhow::Result<()> {
    sqlx::query("UPDATE tasks SET lease_until = now() - interval '1 second' WHERE status = 'running'")
        .execute(&st.db)
        .await?;
    give_up(st).await?;
    sqlx::query("UPDATE tasks SET status = 'queued', lease_until = NULL WHERE status = 'running'")
        .execute(&st.db)
        .await?;
    sqlx::query(
        "UPDATE sessions s SET status = 'queued' WHERE s.status = 'running'
           AND EXISTS (SELECT 1 FROM tasks t WHERE t.session_id = s.id AND t.status = 'queued')",
    )
    .execute(&st.db)
    .await?;
    // Nothing will run these again. (Subagents go on with the call that made them.)
    sqlx::query(
        "UPDATE sessions s SET status = 'error', error = $1 WHERE s.status = 'running' AND s.parent_session_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.session_id = s.id AND t.status IN ('queued', 'running'))",
    )
    .bind(INTERRUPTED)
    .execute(&st.db)
    .await?;
    // Subagents that go on by themselves: those of a run that waits for a person go on
    // now, those of a queued run with it, and those of a run that is over stop.
    let parents: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT DISTINCT p.id, p.status FROM sessions c JOIN sessions p ON p.id = c.parent_session_id
         WHERE c.report_due AND c.report IS NULL AND p.status NOT IN ('running', 'queued')",
    )
    .fetch_all(&st.db)
    .await?;
    for (parent, status) in parents {
        if status == "waiting" {
            delegate::resume(st, parent).await;
        } else {
            delegate::stop_all(st, parent).await;
        }
    }
    // Subagents of runs that are over, which no call will go on with.
    sqlx::query(
        "UPDATE sessions c SET status = 'idle' FROM sessions p
         WHERE c.parent_session_id = p.id AND c.kind = 'delegate' AND c.status IN ('running', 'queued') AND NOT c.report_due
           AND p.status NOT IN ('running', 'queued')",
    )
    .execute(&st.db)
    .await?;
    Ok(())
}

const INTERRUPTED: &str = "the run was interrupted by server restarts; send a message to continue";

/// Fail the runs that lost their process three times at the same step.
async fn give_up(st: &AppState) -> anyhow::Result<()> {
    sqlx::query(
        "WITH dead AS (
            UPDATE tasks SET status = 'failed' WHERE status = 'running' AND lease_until < now() AND attempts >= 3
            RETURNING session_id)
         UPDATE sessions SET status = 'error', error = $1, updated_at = now() WHERE id IN (SELECT session_id FROM dead)",
    )
    .bind(INTERRUPTED)
    .execute(&st.db)
    .await?;
    Ok(())
}

pub fn spawn_workers(st: AppState, concurrency: usize) {
    tokio::spawn(async move {
        let sem = std::sync::Arc::new(Semaphore::new(concurrency));
        loop {
            let permit = tokio::select! {
                p = sem.clone().acquire_owned() => p.expect("semaphore"),
                _ = st.runtime.drain.cancelled() => break,
            };
            if st.runtime.drain.is_cancelled() {
                break;
            }
            match claim(&st).await {
                Ok(Some((task, session))) => {
                    let st = st.clone();
                    st.runtime.slots.lock().expect("lock").insert(session, permit);
                    st.runtime.runs.clone().spawn(async move { run_task(&st, task, session).await });
                }
                Ok(None) => {
                    drop(permit);
                    tokio::select! {
                        _ = st.runtime.wake.notified() => {}
                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    }
                }
                Err(e) => {
                    drop(permit);
                    tracing::error!("task queue error: {e:#}");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    });
}

async fn claim(st: &AppState) -> anyhow::Result<Option<(Uuid, Uuid)>> {
    // Tasks whose lease expired (crashed worker) are retried up to 3 times.
    give_up(st).await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "UPDATE tasks SET status = 'running', lease_until = now() + interval '5 minutes', attempts = attempts + 1
         WHERE id = (
            SELECT t.id FROM tasks t
            WHERE (t.status = 'queued' OR (t.status = 'running' AND t.lease_until < now()))
              AND NOT EXISTS (SELECT 1 FROM tasks o WHERE o.session_id = t.session_id AND o.id <> t.id
                              AND o.status = 'running' AND o.lease_until >= now())
            ORDER BY t.created_at FOR UPDATE SKIP LOCKED LIMIT 1)
         RETURNING id, session_id",
    )
    .fetch_optional(&st.db)
    .await?;
    Ok(row)
}

async fn run_task(st: &AppState, task: Uuid, session: Uuid) {
    let cancel = CancellationToken::new();
    st.runtime.cancels.lock().expect("lock").insert(session, cancel.clone());
    // Keep the lease alive while running.
    let lease_db = st.db.clone();
    let lease = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let _ = sqlx::query("UPDATE tasks SET lease_until = now() + interval '5 minutes' WHERE id = $1")
                .bind(task)
                .execute(&lease_db)
                .await;
        }
    });
    let outcome = run_session(st, session, &cancel).await;
    lease.abort();
    // The session's next run may be claimed as soon as this task is marked as ended.
    let slot = st.runtime.slots.lock().expect("lock").remove(&session);
    st.runtime.cancels.lock().expect("lock").remove(&session);
    let task_status = match &outcome {
        Ok(Outcome::Done) | Ok(Outcome::Waiting) => "done",
        Ok(Outcome::Cancelled) => "cancelled",
        // For the next process; a restart is not a failed attempt.
        Ok(Outcome::Parked) => "queued",
        Err(_) => "failed",
    };
    let _ = sqlx::query(
        "UPDATE tasks SET status = $2, attempts = attempts - CASE WHEN $2 = 'queued' THEN 1 ELSE 0 END WHERE id = $1",
    )
    .bind(task)
    .bind(task_status)
    .execute(&st.db)
    .await;
    st.runtime.steps.lock().expect("lock").remove(&session);
    if matches!(outcome, Ok(Outcome::Cancelled) | Err(_)) {
        // Nobody would read what they find. (A run that waits for a person goes on.)
        delegate::stop_all(st, session).await;
    }
    if matches!(outcome, Ok(Outcome::Parked)) {
        park(st, session).await;
    } else if finish(st, session, &outcome).await == "waiting" {
        // Everything may have been decided before the session was marked waiting.
        if let Err(e) = approvals::resume_if_ready(st, session).await {
            tracing::warn!(%session, "resuming after approvals: {e:#}");
        }
    } else {
        // A message sent while the run was ending starts the next run; after Stop
        // it only joins the conversation.
        let r = if matches!(outcome, Ok(Outcome::Cancelled)) {
            steer::park(st, session).await
        } else {
            steer::deliver_leftover(st, session).await
        };
        if let Err(e) = r {
            tracing::warn!(%session, "delivering queued messages: {e:#}");
        }
    }
    drop(slot);
}

/// A run's wait for room at a provider (see [`throttle`]). Its worker slot goes to another
/// run meanwhile, or runs waiting for one provider would hold up those of every other.
struct RoomWait<'a> {
    st: &'a AppState,
    session: Uuid,
    slots: Mutex<Option<std::sync::Arc<Semaphore>>>,
}

impl<'a> RoomWait<'a> {
    fn new(st: &'a AppState, session: Uuid) -> Self {
        Self { st, session, slots: Mutex::new(None) }
    }

    fn begin(&self, busy: &throttle::Busy) {
        let ev = json!({ "type": "model_wait", "provider": busy.provider, "reason": busy.to_string() });
        self.st.runtime.waits.lock().expect("lock").insert(self.session, ev.clone());
        self.st.runtime.emit(self.session, ev);
        if let Some(slot) = self.st.runtime.slots.lock().expect("lock").remove(&self.session) {
            *self.slots.lock().expect("lock") = Some(slot.semaphore().clone());
        }
    }

    /// The run goes on even when every slot is taken by now: its place at the provider
    /// should not stay unused while it waits for one.
    fn end(&self) {
        self.st.runtime.waits.lock().expect("lock").remove(&self.session);
        let slots = self.slots.lock().expect("lock").take();
        if let Some(slot) = slots.and_then(|s| s.try_acquire_owned().ok()) {
            self.st.runtime.slots.lock().expect("lock").insert(self.session, slot);
        }
    }
}

impl Drop for RoomWait<'_> {
    /// Also when the run is stopped while it waits.
    fn drop(&mut self) {
        self.st.runtime.waits.lock().expect("lock").remove(&self.session);
    }
}

/// Show a run that stopped for the restart as waiting to go on. It did not end, so
/// nobody is told that it did.
async fn park(st: &AppState, session: Uuid) {
    let _ = sqlx::query("UPDATE sessions SET status = 'queued', updated_at = now() WHERE id = $1")
        .bind(session)
        .execute(&st.db)
        .await;
    st.runtime.emit(session, json!({ "type": "status", "status": "queued" }));
}

/// Store how a run ended and tell the panel; returns the session's new status.
async fn finish(st: &AppState, session: Uuid, outcome: &Result<Outcome, RunError>) -> &'static str {
    let (sess_status, err) = match outcome {
        Ok(Outcome::Done) | Ok(Outcome::Cancelled) => ("idle", None),
        Ok(Outcome::Waiting) => ("waiting", None),
        Ok(Outcome::Parked) => ("queued", None),
        Err(e) => ("error", Some(e.to_string())),
    };
    let _ = sqlx::query("UPDATE sessions SET status = $2, error = $3, updated_at = now() WHERE id = $1")
        .bind(session)
        .bind(sess_status)
        .bind(&err)
        .execute(&st.db)
        .await;
    if sess_status != "waiting" {
        // What the agent sent here from its other sessions while this ran.
        message::flush(st, session).await;
    }
    if let Some(e) = &err {
        tracing::warn!(%session, "run failed: {e}");
        st.runtime.emit(session, json!({ "type": "error", "message": e }));
    }
    st.runtime.emit(session, json!({ "type": "status", "status": sess_status }));
    st.runtime.emit(session, json!({ "type": "done" }));
    crate::channels::run_ended(st, session, sess_status, err.clone());
    rooms::run_ended(st, session, sess_status, err.clone());
    message::run_ended(st, session, sess_status, err.clone());
    hooks::run_end(st, session, sess_status, err);
    sess_status
}

/// Run a subagent's session to the end (see [`delegate`]). Boxed with a named type so
/// that a run can contain the run of its subagent. False when it stopped for a restart
/// of the server, to go on later.
pub(crate) fn run_child(
    st: AppState,
    session: Uuid,
    cancel: CancellationToken,
) -> futures::future::BoxFuture<'static, Result<bool, String>> {
    Box::pin(async move {
        let outcome = run_session(&st, session, &cancel).await;
        st.runtime.cancels.lock().expect("lock").remove(&session);
        st.runtime.steps.lock().expect("lock").remove(&session);
        if matches!(outcome, Ok(Outcome::Parked)) {
            park(&st, session).await;
            return Ok(false);
        }
        finish(&st, session, &outcome).await;
        match outcome {
            Ok(Outcome::Done) => Ok(true),
            Ok(Outcome::Parked) => Ok(false),
            Ok(Outcome::Cancelled) => Err("it was stopped".into()),
            Ok(Outcome::Waiting) => Err("it waited for an approval".into()),
            Err(e) => Err(e.0),
        }
    })
}

enum Outcome {
    Done,
    Cancelled,
    /// A tool call waits for a person; a decision queues the session again.
    Waiting,
    /// The server is stopping; the run goes on after the restart.
    Parked,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct RunError(String);

fn re(e: impl std::fmt::Display) -> RunError {
    RunError(e.to_string())
}

pub async fn load_history(st: &AppState, session: Uuid) -> anyhow::Result<Vec<(i64, Message)>> {
    Ok(load_from(st, session, i64::MIN).await?.0)
}

/// Memories recalled for messages of a session, by message id: '' where nothing matched,
/// no entry where they were not looked up. Each is attached to its message in every later
/// request too, so the prompt keeps the same bytes and the provider's prompt cache keeps
/// matching.
type Recalls = HashMap<i64, String>;

/// The messages of a session from one of them on, and what was recalled for them.
async fn load_from(st: &AppState, session: Uuid, from: i64) -> anyhow::Result<(Vec<(i64, Message)>, Recalls)> {
    let rows: Vec<(i64, String, sqlx::types::Json<Vec<ContentBlock>>, Option<String>)> =
        sqlx::query_as("SELECT id, role, content, recall FROM messages WHERE session_id = $1 AND id >= $2 ORDER BY id")
            .bind(session)
            .bind(from)
            .fetch_all(&st.db)
            .await?;
    let mut recalls = Recalls::new();
    let mut history = Vec::with_capacity(rows.len());
    for (id, role, content, recall) in rows {
        let role = if role == "user" { Role::User } else { Role::Assistant };
        history.push((id, Message { role, content: content.0 }));
        if let Some(r) = recall {
            recalls.insert(id, r);
        }
    }
    Ok((history, recalls))
}

pub(crate) async fn save_message(st: &AppState, session: Uuid, m: &Message) -> anyhow::Result<i64> {
    let id: i64 = sqlx::query_scalar(
        "WITH s AS (UPDATE sessions SET updated_at = now() WHERE id = $1)
         INSERT INTO messages (session_id, role, content) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(session)
    .bind(if m.role == Role::User { "user" } else { "assistant" })
    .bind(pg_json(&m.content)?)
    .fetch_one(&st.db)
    .await?;
    st.runtime
        .emit(session, json!({ "type": "message", "message": { "id": id, "role": m.role, "content": m.content } }));
    Ok(id)
}

type Call = (String, String, Value);

/// Tool calls of the last assistant message that have no result yet (a run stopped
/// for approval, or died, between a call and its result).
fn pending_calls(history: &[(i64, Message)]) -> Vec<Call> {
    let Some(pos) = history.iter().rposition(|(_, m)| m.role == Role::Assistant) else { return Vec::new() };
    let answered: Vec<&str> = history[pos + 1..]
        .iter()
        .flat_map(|(_, m)| &m.content)
        .filter_map(|b| match b {
            ContentBlock::ToolResult { tool_use_id, .. } => Some(tool_use_id.as_str()),
            _ => None,
        })
        .collect();
    history[pos]
        .1
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::ToolUse { id, name, input } if !answered.contains(&id.as_str()) => {
                Some((id.clone(), name.clone(), input.clone()))
            }
            _ => None,
        })
        .collect()
}

fn error_results(ids: &[String], msg: &str) -> Message {
    Message {
        role: Role::User,
        content: ids
            .iter()
            .map(|id| ContentBlock::ToolResult {
                tool_use_id: id.clone(),
                content: vec![ToolResultPart::Text { text: msg.into() }],
                is_error: true,
            })
            .collect(),
    }
}

/// Recall memories related to the user message that started this run, once, and keep
/// them with the message ('' when nothing matched).
async fn recall_for(
    st: &AppState,
    session: Uuid,
    agent: &tools::AgentRow,
    history: &[(i64, Message)],
    recalls: &mut Recalls,
) {
    let Some((idx, text)) = history.iter().rev().find_map(|(i, m)| {
        let text: Vec<&str> = m
            .content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        (m.role == Role::User && !text.is_empty()).then(|| (*i, text.join("\n")))
    }) else {
        return;
    };
    if recalls.contains_key(&idx) {
        return; // Recalled before.
    }
    let block = match memory::recall(st, agent, &text).await {
        Some((block, names)) => {
            st.runtime.emit(session, json!({ "type": "memory_recall", "memories": names }));
            block
        }
        None => String::new(),
    };
    let _ = sqlx::query("UPDATE messages SET recall = $2 WHERE id = $1").bind(idx).bind(&block).execute(&st.db).await;
    recalls.insert(idx, block);
}

/// What the model is sent: the compaction summary (if any), then the messages after
/// it, with recalled memories attached to the message they were recalled for.
fn request_messages(
    compaction: &Option<compact::Compaction>,
    history: &[(i64, Message)],
    recalls: &Recalls,
) -> Vec<Message> {
    let mut out = Vec::with_capacity(history.len() + 1);
    if let Some(c) = compaction {
        out.push(compact::summary_message(&c.summary));
    }
    for (id, m) in history {
        let mut m = m.clone();
        // Attached files, and pictures kept on the computer, reach the model as notes
        // saying where they are, after what the person wrote: it opens them with its
        // tools.
        let kept = |b: &ContentBlock| {
            matches!(b, ContentBlock::File { .. })
                || (m.role == Role::User && matches!(b, ContentBlock::Image { file: Some(_), .. }))
        };
        if m.content.iter().any(kept) {
            let (files, mut rest): (Vec<_>, Vec<_>) = std::mem::take(&mut m.content).into_iter().partition(kept);
            rest.extend(
                files
                    .iter()
                    .filter_map(|f| f.file_note().or_else(|| f.image_note()))
                    .map(|text| ContentBlock::Text { text }),
            );
            m.content = rest;
        }
        // Files the agent sent are for the chat; the result's text already says so.
        for b in &mut m.content {
            if let ContentBlock::ToolResult { content, .. } = b {
                content.retain(|p| !matches!(p, ToolResultPart::File { .. }));
            }
        }
        if let Some(text) = recalls.get(id).filter(|t| !t.is_empty()) {
            m.content.push(ContentBlock::Text { text: text.clone() });
        }
        out.push(m);
    }
    delegate::late_results(&mut out);
    normalize(out)
}

/// Merge consecutive user messages (e.g. tool results followed by a new chat message)
/// so the request alternates roles. Tool results go first in a merged message, as
/// providers require them right after the calls they answer.
fn normalize(history: Vec<Message>) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    for m in history {
        match out.last_mut() {
            Some(last) if last.role == m.role => {
                last.content.extend(m.content);
                if last.role == Role::User {
                    let (mut results, rest): (Vec<_>, Vec<_>) =
                        last.content.drain(..).partition(|b| matches!(b, ContentBlock::ToolResult { .. }));
                    results.extend(rest);
                    last.content = results;
                }
            }
            _ => out.push(m),
        }
    }
    out
}

/// Count a model call's tokens: in its session (if it was made for one), toward the
/// agent's daily budget, and against the provider credential and model that served it
/// (`by`), for the provider's usage windows. `context` is what filled the session's
/// context on that call.
///
/// It runs on every turn, so it is one statement and one commit. It locks the agent
/// first, as deleting an agent does, so that the two never wait for each other.
pub(crate) async fn add_usage(
    st: &AppState,
    session: Option<Uuid>,
    agent: Uuid,
    (credential, model): (Option<Uuid>, &str),
    usage: &gx_llm::Usage,
    context: Option<&Value>,
) {
    let _ = sqlx::query(
        "WITH a AS (SELECT id FROM agents WHERE id = $2 FOR KEY SHARE), s AS (
            UPDATE sessions SET input_tokens = input_tokens + $5, output_tokens = output_tokens + $6,
                cache_read_tokens = cache_read_tokens + $7, cache_write_tokens = cache_write_tokens + $8,
                context = COALESCE($9, context) FROM a WHERE sessions.id = $1
         ), p AS (
            INSERT INTO provider_usage (credential_id, agent_id, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens)
            SELECT c.id, a.id, $4, $5, $6, $7, $8 FROM a, provider_credentials c WHERE c.id = $3
         )
         INSERT INTO agent_usage_daily (agent_id, day, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens)
         SELECT id, (now() AT TIME ZONE 'UTC')::date, $5, $6, $7, $8 FROM a
         ON CONFLICT (agent_id, day) DO UPDATE SET input_tokens = agent_usage_daily.input_tokens + EXCLUDED.input_tokens,
             output_tokens = agent_usage_daily.output_tokens + EXCLUDED.output_tokens,
             cache_read_tokens = agent_usage_daily.cache_read_tokens + EXCLUDED.cache_read_tokens,
             cache_write_tokens = agent_usage_daily.cache_write_tokens + EXCLUDED.cache_write_tokens",
    )
    .bind(session)
    .bind(agent)
    .bind(credential)
    .bind(model)
    .bind(usage.input_tokens as i64)
    .bind(usage.output_tokens as i64)
    .bind(usage.cache_read_tokens as i64)
    .bind(usage.cache_write_tokens as i64)
    .bind(context)
    .execute(&st.db)
    .await;
}

/// Count a model call no agent made (`crate::gateway`) toward its provider's usage.
pub(crate) async fn add_api_usage(st: &AppState, credential: Option<Uuid>, model: &str, usage: &gx_llm::Usage) {
    let _ = sqlx::query(
        "INSERT INTO provider_usage (credential_id, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens)
         SELECT id, $2, $3, $4, $5, $6 FROM provider_credentials WHERE id = $1",
    )
    .bind(credential)
    .bind(model)
    .bind(usage.input_tokens as i64)
    .bind(usage.output_tokens as i64)
    .bind(usage.cache_read_tokens as i64)
    .bind(usage.cache_write_tokens as i64)
    .execute(&st.db)
    .await;
}

/// Stop the run when the session or the agent's day used up its token budget.
async fn check_budget(st: &AppState, session: Uuid, agent: Uuid, h: &harness::Harness) -> Result<(), RunError> {
    if h.session_tokens.is_none() && h.daily_tokens.is_none() {
        return Ok(());
    }
    let (used_session, used_today): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT input_tokens + output_tokens FROM sessions WHERE id = $1),
                COALESCE((SELECT input_tokens + output_tokens FROM agent_usage_daily
                          WHERE agent_id = $2 AND day = (now() AT TIME ZONE 'UTC')::date), 0)",
    )
    .bind(session)
    .bind(agent)
    .fetch_one(&st.db)
    .await
    .map_err(re)?;
    if let Some(max) = h.session_tokens.filter(|m| used_session as u64 >= *m) {
        return Err(RunError(format!("this session used its token budget ({used_session} of {max} tokens)")));
    }
    if let Some(max) = h.daily_tokens.filter(|m| used_today as u64 >= *m) {
        return Err(RunError(format!(
            "the agent used its daily token budget ({used_today} of {max} tokens); it resets at midnight UTC"
        )));
    }
    Ok(())
}

async fn room_to_compact(
    st: &AppState,
    session: Uuid,
    provider: Uuid,
    tokens: u64,
) -> Result<throttle::Permit, throttle::Busy> {
    match throttle::enter(st, provider, tokens, Some(Duration::ZERO)).await {
        Err(busy) => {
            let wait = RoomWait::new(st, session);
            wait.begin(&busy);
            let r = throttle::enter(st, provider, tokens, None).await;
            wait.end();
            r
        }
        ok => ok,
    }
}

/// Summarize the older part of the conversation. Returns None when there is nothing
/// to compact (the conversation is one long turn).
#[allow(clippy::too_many_arguments)]
async fn compact_now(
    st: &AppState,
    session: Uuid,
    agent: Uuid,
    provider: &Provider,
    (credential, model): (Option<Uuid>, &str),
    harness: &harness::Harness,
    window: u64,
    previous: &Option<compact::Compaction>,
    history: &[(i64, Message)],
    before: u64,
) -> Result<Option<compact::Compaction>, RunError> {
    let Some(i) = compact::split_point(history, compact::tail_budget(window, harness.compact_at())) else {
        return Ok(None);
    };
    let older = &history[..i];
    let prev = previous.as_ref().map(|c| c.summary.as_str());
    let dropped: u64 = older.iter().map(|(_, m)| compact::message_tokens(m)).sum::<u64>()
        + prev.map(|p| compact::message_tokens(&compact::summary_message(p))).unwrap_or(0);
    // Not worth a model call when the recent turns are what fills the window.
    if dropped < before / 10 {
        return Ok(None);
    }
    let permit = match credential {
        Some(c) => match room_to_compact(st, session, c, dropped).await {
            Ok(p) => Some(p),
            Err(busy) => {
                // The next step tries again, on another model if this one stays full. A
                // summary made without the model would lose more than waiting does.
                tracing::info!(%session, "not compacting yet: {busy}");
                return Ok(None);
            }
        },
        None => None,
    };
    st.runtime.emit(session, json!({ "type": "compacting" }));
    let (summary, fallback) = match compact::summarize(provider, model, prev, older, window).await {
        Ok((s, usage)) => {
            if let Some(p) = &permit {
                p.settle(&usage);
            }
            add_usage(st, Some(session), agent, (credential, model), &usage, None).await;
            (s, false)
        }
        Err(e) => {
            tracing::warn!(%session, "summarizing for compaction failed: {e}");
            (compact::fallback_summary(prev, older), true)
        }
    };
    let after = before.saturating_sub(dropped) + compact::message_tokens(&compact::summary_message(&summary));
    let c = compact::Compaction { through: history[i].0, summary };
    compact::store(st, session, &c, before, after, fallback).await.map_err(re)?;
    Ok(Some(c))
}

pub async fn provider_for(st: &AppState, credential: Option<Uuid>) -> Result<Provider, RunError> {
    let cred = credential.ok_or_else(|| RunError("this agent has no provider; pick one in its settings".into()))?;
    let (kind, base_url, region, api_key) = load_credential(st, cred).await?;
    let custom = if kind == ProviderKind::Plugin.as_str() { Some(plugin_api(st, cred).await?.into()) } else { None };
    let kind = ProviderKind::parse(&kind).ok_or_else(|| RunError(format!("unknown provider kind {kind}")))?;
    let api_key = match (kind, api_key) {
        (ProviderKind::ChatgptCodex, Some(secret)) => Some(fresh_codex_tokens(st, cred, secret).await?),
        (_, k) => k,
    };
    Ok(Provider { kind, base_url, api_key, region, custom })
}

/// What the plugin of a provider of kind `plugin` declares, as installed now.
async fn plugin_api(st: &AppState, cred: Uuid) -> Result<gx_llm::CustomApi, RunError> {
    let (plugin, enabled, name, decl): (String, bool, String, Option<Value>) = sqlx::query_as(
        "SELECT p.name, p.enabled, c.plugin_provider, p.providers -> c.plugin_provider
         FROM provider_credentials c JOIN agent_plugins p ON p.id = c.plugin_id WHERE c.id = $1",
    )
    .bind(cred)
    .fetch_optional(&st.db)
    .await
    .map_err(re)?
    .ok_or_else(|| RunError("the plugin of this provider was removed".into()))?;
    if !enabled {
        return Err(RunError(format!("this provider comes from the plugin {plugin}, which is turned off")));
    }
    let decl = decl.ok_or_else(|| RunError(format!("the plugin {plugin} no longer offers the provider {name}")))?;
    crate::plugins::provider_api(&plugin, &name, &decl).map_err(RunError)
}

type Credential = (String, Option<String>, Option<String>, Option<String>);

async fn load_credential(st: &AppState, cred: Uuid) -> Result<Credential, RunError> {
    let row: Option<(String, Option<String>, Option<String>, Option<Vec<u8>>)> =
        sqlx::query_as("SELECT kind, base_url, region, api_key_enc FROM provider_credentials WHERE id = $1")
            .bind(cred)
            .fetch_optional(&st.db)
            .await
            .map_err(re)?;
    let (kind, base_url, region, key) = row.ok_or_else(|| RunError("the agent's provider was deleted".into()))?;
    let api_key = match key {
        Some(k) => Some(st.crypto.open_string(&k).map_err(re)?),
        None => None,
    };
    Ok((kind, base_url, region, api_key))
}

/// ChatGPT access tokens expire and refresh tokens rotate on use, so refreshes are
/// serialized and the new tokens are stored before anyone uses them.
async fn fresh_codex_tokens(st: &AppState, cred: Uuid, secret: String) -> Result<String, RunError> {
    use gx_llm::codex::Tokens;
    static REFRESH: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    if !Tokens::parse(&secret).map_err(re)?.needs_refresh() {
        return Ok(secret);
    }
    let _guard = REFRESH.get_or_init(Default::default).lock().await;
    // Another run may have refreshed while we waited.
    let (.., current) = load_credential(st, cred).await?;
    let tokens = Tokens::parse(current.as_deref().unwrap_or(&secret)).map_err(re)?;
    if !tokens.needs_refresh() {
        return Ok(tokens.to_json());
    }
    let fresh = tokens.refresh().await.map_err(re)?.to_json();
    sqlx::query("UPDATE provider_credentials SET api_key_enc = $2, key_hint = $3 WHERE id = $1")
        .bind(cred)
        .bind(st.crypto.seal(fresh.as_bytes()))
        .bind(gx_llm::secret_hint(ProviderKind::ChatgptCodex, &fresh))
        .execute(&st.db)
        .await
        .map_err(re)?;
    Ok(fresh)
}

/// What a run needs of its session.
#[derive(sqlx::FromRow)]
struct RunSession {
    agent_id: Uuid,
    org_id: Uuid,
    kind: String,
    limits: Option<Value>,
}

async fn run_session(st: &AppState, session: Uuid, cancel: &CancellationToken) -> Result<Outcome, RunError> {
    if st.runtime.drain.is_cancelled() {
        return Ok(Outcome::Parked);
    }
    let sess: RunSession = sqlx::query_as(
        "UPDATE sessions SET status = 'running', updated_at = now() WHERE id = $1 RETURNING agent_id, org_id, kind, limits",
    )
    .bind(session)
    .fetch_one(&st.db)
    .await
    .map_err(re)?;
    st.runtime.emit(session, json!({ "type": "status", "status": "running" }));

    let limits: Option<delegate::Limits> = sess.limits.and_then(|v| serde_json::from_value(v).ok());
    let ctx = tools::AgentCtx::load(st, sess.agent_id, session, &sess.kind, limits.as_ref()).await?;
    delegate::resume(st, session).await;
    let harness = ctx.agent.harness();
    let mut compaction = compact::latest(st, session).await.map_err(re)?;
    let from = compaction.as_ref().map_or(i64::MIN, |c| c.through);
    let (mut history, mut recall) = load_from(st, session, from).await.map_err(re)?;
    // From here on `history` is what the model sees; the stored messages keep whole results.
    let mut squeezer = squeeze::Squeezer::new(harness.compress_results());
    for (id, m) in &mut history {
        squeezer.apply(*id, m);
    }
    // Finish the calls of the last turn that have no result: approved or denied while
    // the session waited, or interrupted when a run died between a call and its result.
    let pending = pending_calls(&history);
    if !pending.is_empty() {
        let ids: Vec<String> = pending.iter().map(|c| c.0.clone()).collect();
        let decided = approvals::for_calls(st, session, &ids).await.map_err(re)?;
        if decided.values().any(|d| d.status == "pending") {
            return Ok(Outcome::Waiting);
        }
        let mut refusals = Vec::new();
        for (id, name, input) in &pending {
            // A subagent the restart stopped goes on; it was allowed when it started.
            if name == delegate::TOOL && delegate::earlier(st, session, id).await.is_some() {
                refusals.push(None);
                continue;
            }
            refusals.push(if decided.is_empty() {
                Some("The run was interrupted before this tool finished (the server restarted). It may have run partly; check before doing it again.".to_string())
            } else {
                match decided.get(id) {
                    Some(d) if d.status == "approved" => None,
                    Some(d) => Some(approvals::refusal(d, harness.approval_timeout_mins())),
                    // Calls of the same turn the policy allowed run now.
                    None => match ctx.verdict(name, input).await {
                        Verdict::Allow => None,
                        Verdict::Deny(why) => Some(why),
                        Verdict::Ask(_) => Some("This call was not approved.".into()),
                    },
                }
            });
        }
        let Some(mut m) = run_calls(st, session, &ctx, pending, refusals, cancel, None).await? else {
            return Ok(Outcome::Cancelled);
        };
        if !m.content.is_empty() {
            let id = save_message(st, session, &m).await.map_err(re)?;
            squeezer.apply(id, &mut m);
            history.push((id, m));
        }
    } else if history.last().is_some_and(|(_, m)| m.role == Role::Assistant) && !steer::has_pending(st, session).await {
        // Unless the restart came while the run waited for its subagents.
        if !delegate::pending(st, session).await {
            return Ok(Outcome::Done);
        }
        match delegate::wait(st, session, cancel).await {
            delegate::Waited::News => {}
            delegate::Waited::Cancelled => return Ok(Outcome::Cancelled),
            delegate::Waited::Parked => return Ok(Outcome::Parked),
        }
    }
    // The agent's model rule or its own model, then its fallbacks. Once a run moves on to
    // another model it stays there; the next run starts from the first again.
    let asked = route::conversation(&history, compaction.as_ref().map(|c| c.summary.as_str()));
    let mut lineup = tokio::select! {
        l = models::Lineup::load(st, &ctx.agent, session, asked) => l?,
        _ = cancel.cancelled() => return Ok(Outcome::Cancelled),
        _ = st.runtime.cut.cancelled() => return Ok(Outcome::Parked),
    };
    let mut provider = lineup.open(st).await?;
    // The model `provider` and `lim` are for.
    let mut opened = lineup.active();
    let mut lim = limits::for_run(st, lineup.current().credential, &lineup.current().model, &harness).await;
    let specs = ctx.specs().await;
    let system_parts = ctx.system_parts().await;
    let system: String = system_parts.iter().map(|(_, s)| s.as_str()).collect();
    if ctx.agent.has("memory") {
        recall_for(st, session, &ctx.agent, &history, &mut recall).await;
    }
    // Set when the provider said the request did not fit: compact, then retry once.
    let mut force_compact = false;
    let mut overflow_retried = false;

    let max_turns = harness.max_turns();
    // The last response was cut off by the provider to be continued: parking there would
    // read as a finished answer.
    let mut paused = false;
    // Whether a model answered in this run.
    let mut got_on = false;
    'turns: for _ in (0..).take_while(|t| max_turns.is_none_or(|m| *t < m)) {
        if cancel.is_cancelled() {
            return Ok(Outcome::Cancelled);
        }
        if st.runtime.drain.is_cancelled() && !paused {
            return Ok(Outcome::Parked);
        }
        check_budget(st, session, sess.agent_id, &harness).await?;
        // Results of subagents that ended since, then messages sent while the run was
        // going, reach the model now.
        history.extend(delegate::deliver(st, session).await.map_err(re)?);
        let steering = steer::take(st, session).await.map_err(re)?;
        if !steering.is_empty() {
            let m = Message { role: Role::User, content: steering };
            let id = save_message(st, session, &m).await.map_err(re)?;
            history.push((id, m));
        }
        let step = st.runtime.step(session, cancel);
        let mut messages = request_messages(&compaction, &history, &recall);
        let mut est = compact::request_tokens(&system, &specs, &messages);
        if force_compact || est as f64 > lim.context_window as f64 * harness.compact_at() {
            force_compact = false;
            let done = tokio::select! {
                r = compact_now(st, session, sess.agent_id, &provider, (lineup.current().credential, &lineup.current().model), &harness, lim.context_window, &compaction, &history, est) => r?,
                _ = cancel.cancelled() => return Ok(Outcome::Cancelled),
                _ = st.runtime.cut.cancelled() => return Ok(Outcome::Parked),
            };
            if let Some(c) = done {
                history.retain(|(id, _)| *id >= c.through);
                compaction = Some(c);
                messages = request_messages(&compaction, &history, &recall);
                est = compact::request_tokens(&system, &specs, &messages);
            }
        }
        // Taken by the first request; one to another model after it failed makes them again.
        let mut messages = Some(messages);
        // Why the run moves on to another model.
        let mut failure: Option<String> = None;
        let (content, stop, usage) = loop {
            let wait = RoomWait::new(st, session);
            let permit = tokio::select! {
                p = lineup.enter(st, est, |busy| wait.begin(busy)) => p.map_err(|e| failure.take().map_or(e, RunError))?,
                // Waiting for room can take long, and nothing is lost by asking again later.
                _ = st.runtime.drain.cancelled(), if !paused => return Ok(Outcome::Parked),
                _ = st.runtime.cut.cancelled() => return Ok(Outcome::Parked),
                _ = step.cancelled() => {
                    if cancel.is_cancelled() {
                        return Ok(Outcome::Cancelled);
                    }
                    wait.end();
                    continue 'turns;
                }
            };
            wait.end();
            if lineup.active() != opened {
                let (cred, model) = (lineup.current().credential, lineup.current().model.clone());
                match provider_for(st, cred).await {
                    Ok(p) => provider = p,
                    Err(e) => {
                        tracing::warn!(%session, "model {model} unusable: {e}");
                        if lineup.fail() {
                            continue;
                        }
                        return Err(failure.map_or(e, RunError));
                    }
                }
                let from = &lineup.at(opened).model;
                let why = failure.clone().unwrap_or_else(|| "its provider is at its limit".into());
                tracing::warn!(%session, "{from} gave way to {model}: {why}");
                st.runtime.emit(session, json!({ "type": "model_fallback", "from": from, "to": model, "error": why }));
                opened = lineup.active();
                lim = limits::for_run(st, cred, &model, &harness).await;
            }
            let req = ChatRequest {
                model: lineup.current().model.clone(),
                system: system.clone(),
                messages: messages.take().unwrap_or_else(|| request_messages(&compaction, &history, &recall)),
                tools: specs.clone(),
                // Within what the model allows, when its provider says.
                max_tokens: lim.max_output.map_or(MAX_TOKENS, |m| m.min(u64::from(MAX_TOKENS)) as u32),
                effort: ctx
                    .agent
                    .effort
                    .clone()
                    .or_else(|| provider.kind.default_effort(&lineup.current().model).map(String::from)),
                session_id: Some(session.to_string()),
                long_cache: harness.long_cache(),
                options: Default::default(),
            };
            let turn = tokio::select! {
                t = model_turn(st, session, &provider, req, &step) => t,
                _ = st.runtime.cut.cancelled() => {
                    st.runtime.emit(session, json!({ "type": "retry" }));
                    return Ok(Outcome::Parked);
                }
            };
            match turn {
                Ok(Some(t)) => {
                    if let Some(p) = &permit {
                        p.settle(&t.2);
                    }
                    break t;
                }
                Ok(None) if cancel.is_cancelled() => return Ok(Outcome::Cancelled),
                Ok(None) => {
                    // Interrupted by a message: drop the partial response and read it.
                    st.runtime.emit(session, json!({ "type": "retry" }));
                    continue 'turns;
                }
                Err(e) if !overflow_retried && compact::is_context_overflow(&e.message) => {
                    tracing::warn!(%session, "context overflow, compacting: {}", e.message);
                    overflow_retried = true;
                    force_compact = true;
                    continue 'turns;
                }
                // Another model may do better; the loop gets room for it and opens it.
                Err(e) if e.can_fall_back && lineup.fail() => failure = Some(e.message),
                Err(e) => return Err(RunError(e.message)),
            }
        };
        overflow_retried = false;
        // What filled the context on this request, for the chat's context meter.
        let mut used = context::breakdown(&context::Inputs {
            model: &lineup.current().model,
            window: lim.context_window,
            compact_at: harness.compact_at(),
            system: &system_parts,
            tools: &specs,
            summary: compaction.as_ref().map(|c| c.summary.as_str()),
            history: &history,
            recalls: &recall,
            compressed: squeezer.saved(&history),
        });
        used["reported_input_tokens"] = json!(usage.input_tokens);
        let by = (lineup.current().credential, lineup.current().model.as_str());
        add_usage(st, Some(session), sess.agent_id, by, &usage, Some(&used)).await;
        st.runtime.emit(session, json!({ "type": "context", "context": used }));
        let mut assistant = Message { role: Role::Assistant, content };
        let assistant_id = save_message(st, session, &assistant).await.map_err(re)?;
        squeezer.apply(assistant_id, &mut assistant);
        let calls: Vec<(String, String, Value)> = assistant
            .content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::ToolUse { id, name, input } => Some((id.clone(), name.clone(), input.clone())),
                _ => None,
            })
            .collect();
        history.push((assistant_id, assistant));
        // The run got on: what restarts it has lived through so far no longer count.
        if !std::mem::replace(&mut got_on, true) {
            let _ = sqlx::query(
                "UPDATE tasks SET attempts = 1 WHERE session_id = $1 AND status = 'running' AND attempts <> 1",
            )
            .bind(session)
            .execute(&st.db)
            .await;
        }
        paused = stop == StopReason::PauseTurn;
        match stop {
            StopReason::PauseTurn => continue,
            StopReason::Refusal => return Err(RunError("the model declined this request".into())),
            StopReason::MaxTokens if calls.is_empty() => {
                return Err(RunError("the reply hit the output token limit".into()));
            }
            _ if calls.is_empty() => {
                if steer::has_pending(st, session).await {
                    continue;
                }
                if delegate::pending(st, session).await {
                    match delegate::wait(st, session, cancel).await {
                        delegate::Waited::News => continue,
                        delegate::Waited::Cancelled => return Ok(Outcome::Cancelled),
                        delegate::Waited::Parked => return Ok(Outcome::Parked),
                    }
                }
                return Ok(Outcome::Done);
            }
            _ => {}
        }
        // Check every call against the tool policy. A call that needs a person stops
        // the whole turn before anything runs; the run resumes once all are decided.
        // A request of a person (a secret, the screen) always waits for one, whatever
        // the policy says unless it denies the call.
        let mut refusals = Vec::with_capacity(calls.len());
        let mut asks = Vec::new();
        for (id, name, input) in &calls {
            let verdict = ctx.verdict(name, input).await;
            let (kind, rule) = match verdict {
                Verdict::Allow => (None, String::new()),
                Verdict::Deny(why) => {
                    refusals.push(Some(why));
                    continue;
                }
                Verdict::Ask(rule) => (Some(approvals::Kind::Tool), rule),
            };
            let kind = match ctx.human_request(name, input).await {
                Some(Err(why)) => {
                    refusals.push(Some(why));
                    continue;
                }
                Some(Ok(k)) => Some(k),
                None => kind,
            };
            refusals.push(kind.map(|kind| {
                let refusal = human::unattended(kind, &sess.kind, &rule);
                asks.push(approvals::Ask {
                    tool_call_id: id.clone(),
                    tool: name.clone(),
                    input: input.clone(),
                    rule,
                    kind,
                });
                refusal
            }));
        }
        let auto_deny = sess.kind == "delegate"
            || sess.kind == "agent"
            || sess.kind == "eval"
            || (harness::unattended_kind(&sess.kind) && harness.unattended == Some(harness::Unattended::Deny));
        if !asks.is_empty() && !auto_deny {
            approvals::create(st, sess.org_id, sess.agent_id, session, &asks, harness.approval_timeout_mins())
                .await
                .map_err(re)?;
            return Ok(Outcome::Waiting);
        }
        let Some(mut m) = run_calls(st, session, &ctx, calls, refusals, cancel, Some(&step)).await? else {
            return Ok(Outcome::Cancelled);
        };
        if !m.content.is_empty() {
            let id = save_message(st, session, &m).await.map_err(re)?;
            squeezer.apply(id, &mut m);
            history.push((id, m));
        }
    }
    Err(RunError(match max_turns {
        Some(1) => "stopped after 1 model turn".into(),
        Some(n) => format!("stopped after {n} model turns"),
        None => unreachable!("an unlimited run only ends from inside the loop"),
    }))
}

/// Run a turn's tool calls in parallel and return every result in one message; a
/// call with a refusal does not run and gets it as an error result. None when the run
/// was cancelled (the cancellation is stored as the calls' results). An interrupted
/// step (`step`) ends the calls still running with an error result and keeps the rest.
/// The first subagent to end answers the turn's other delegate calls too, as does an
/// interrupt: those subagents go on and report later (see [`delegate`]).
/// When the server stops, a delegate call that did not finish has no result in the
/// message: the run makes it again afterwards, and the subagent goes on.
async fn run_calls(
    st: &AppState,
    session: Uuid,
    ctx: &tools::AgentCtx,
    calls: Vec<Call>,
    refusals: Vec<Option<String>>,
    cancel: &CancellationToken,
    step: Option<&CancellationToken>,
) -> Result<Option<Message>, RunError> {
    let ids: Vec<String> = calls.iter().map(|c| c.0.clone()).collect();
    let others = calls.iter().filter(|c| c.1 != delegate::TOOL).count();
    let release = step.map(|s| s.child_token()).unwrap_or_default();
    let turn = std::sync::Arc::new(delegate::Turn::new(others, release));
    st.runtime.turns.lock().expect("lock").insert(session, turn.clone());
    let turn = &turn;
    let exec = futures::future::join_all(calls.into_iter().zip(refusals).map(|((id, name, input), refuse)| async move {
        let tid = id.clone();
        let delegated = name == delegate::TOOL;
        let interrupted = async {
            match step {
                Some(t) if !delegated => t.cancelled().await,
                _ => std::future::pending().await,
            }
        };
        let ended = |text: &str| {
            st.runtime.emit(session, json!({ "type": "tool_result", "id": tid, "text": text, "images": [], "is_error": true, "duration_ms": 0 }));
            ContentBlock::ToolResult { tool_use_id: tid.clone(), content: vec![gx_llm::ToolResultPart::Text { text: text.into() }], is_error: true }
        };
        let r = tokio::select! {
            r = ctx.execute(id, name, input, refuse) => Some(r),
            _ = interrupted => Some(ended("Interrupted: the user sent a new message before this call finished (it may still be running on the computer).")),
            _ = st.runtime.cut.cancelled() => (!delegated).then(|| ended("The server restarted before this call finished (it may still be running on the computer); check before doing it again.")),
        };
        let parked = st.runtime.parked.lock().expect("lock").remove(&(session, tid));
        if !delegated {
            turn.other_ended();
        }
        r.filter(|_| !parked)
    }));
    let r = tokio::select! {
        r = exec => Ok(Some(Message { role: Role::User, content: r.into_iter().flatten().collect() })),
        _ = cancel.cancelled() => {
            let m = error_results(&ids, "Cancelled by the user.");
            save_message(st, session, &m).await.map(|_| None).map_err(re)
        }
    };
    st.runtime.turns.lock().expect("lock").remove(&session);
    r
}

type Turn = (Vec<ContentBlock>, StopReason, gx_llm::Usage);

/// Why a model turn failed, and whether another provider might do better.
struct TurnError {
    message: String,
    can_fall_back: bool,
}

impl From<gx_llm::LlmError> for TurnError {
    fn from(e: gx_llm::LlmError) -> Self {
        Self { can_fall_back: e.can_fall_back(), message: e.to_string() }
    }
}

/// Stream one model response, forwarding text and tool starts as live events.
/// None when the run was cancelled. A stream that breaks after some text was shown
/// tells the panel to drop that text (`retry`) before anything else is tried.
async fn model_turn(
    st: &AppState,
    session: Uuid,
    provider: &Provider,
    req: ChatRequest,
    cancel: &CancellationToken,
) -> Result<Option<Turn>, TurnError> {
    let mut stream = tokio::select! {
        s = provider.stream(req) => s?,
        _ = cancel.cancelled() => return Ok(None),
    };
    let mut shown = false;
    loop {
        let ev = tokio::select! {
            ev = stream.next() => ev,
            _ = cancel.cancelled() => return Ok(None),
        };
        let fail = |e: TurnError| {
            if shown {
                st.runtime.emit(session, json!({ "type": "retry" }));
            }
            Err(e)
        };
        match ev {
            Some(Ok(StreamEvent::TextDelta(t))) => {
                shown = true;
                st.runtime.emit(session, json!({ "type": "text_delta", "text": t }))
            }
            Some(Ok(StreamEvent::ThinkingDelta(t))) => {
                shown = true;
                st.runtime.emit(session, json!({ "type": "thinking_delta", "text": t }))
            }
            Some(Ok(StreamEvent::ToolUseStart { id, name })) => {
                shown = true;
                st.runtime.emit(session, json!({ "type": "tool_start", "id": id, "name": name }))
            }
            Some(Ok(StreamEvent::Done { content, stop_reason, usage })) => {
                return Ok(Some((content, stop_reason, usage)))
            }
            Some(Err(e)) => return fail(e.into()),
            None => return fail(TurnError { message: "model stream ended unexpectedly".into(), can_fall_back: true }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pg_json_replaces_nul_everywhere() {
        let tr = ContentBlock::ToolResult {
            tool_use_id: "a".into(),
            content: vec![ToolResultPart::Text { text: "ELF\0\0x".into() }],
            is_error: false,
        };
        let v = pg_json(&vec![tr]).unwrap();
        assert!(!v.to_string().contains("\\u0000"));
        assert_eq!(v[0]["content"][0]["text"], "ELF\u{FFFD}\u{FFFD}x");
        assert_eq!(pg_json(&json!({ "k\0": 1 })).unwrap(), json!({ "k\u{FFFD}": 1 }));
        assert!(matches!(pg_text("plain"), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn normalize_merges_consecutive_roles() {
        let tr = ContentBlock::ToolResult { tool_use_id: "a".into(), content: vec![], is_error: false };
        let h = vec![
            Message::user_text("hi"),
            Message { role: Role::Assistant, content: vec![] },
            Message { role: Role::User, content: vec![tr.clone()] },
            Message::user_text("also"),
        ];
        let n = normalize(h);
        assert_eq!(n.len(), 3);
        assert_eq!(n[2].content[0], tr);
        // A message queued before the tool results still puts the results first.
        let n = normalize(vec![
            Message { role: Role::Assistant, content: vec![] },
            Message::user_text("wait"),
            Message { role: Role::User, content: vec![tr.clone()] },
        ]);
        assert_eq!(n[1].content[0], tr);
        assert_eq!(n[1].content[1], ContentBlock::Text { text: "wait".into() });
    }

    #[test]
    fn request_messages_start_with_the_summary_and_attach_recall() {
        let c = Some(compact::Compaction { through: 5, summary: "S".into() });
        let h = vec![
            (5, Message { role: Role::Assistant, content: vec![ContentBlock::Text { text: "a".into() }] }),
            (6, Message::user_text("q")),
        ];
        let m = request_messages(&c, &h, &HashMap::from([(6, "R".to_string())]));
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].role, Role::User);
        assert!(m[0].text().contains("S"));
        assert_eq!(m[2].text(), "qR");
        // Recall for a message that was compacted away is dropped.
        let m = request_messages(&c, &h, &HashMap::from([(1, "R".to_string())]));
        assert_eq!(m[2].text(), "q");
    }

    #[test]
    fn attached_files_reach_the_model_as_notes_after_the_text() {
        let file = ContentBlock::File {
            id: "a".into(),
            name: "q3.csv".into(),
            media_type: "text/csv".into(),
            size: 10,
            path: Some("/root/Downloads/q3.csv".into()),
            computer: Some("pc".into()),
            error: None,
        };
        let h =
            vec![(1, Message { role: Role::User, content: vec![file, ContentBlock::Text { text: "sum it".into() }] })];
        let m = request_messages(&None, &h, &HashMap::from([(1, "R".to_string())]));
        assert_eq!(m[0].content.len(), 3);
        assert!(m[0].text().starts_with("sum it[The user attached a file: q3.csv (text/csv, 10 B)"), "{}", m[0].text());
        assert!(m[0].text().ends_with("/root/Downloads/q3.csv; open it with your tools.]R"), "{}", m[0].text());
    }

    #[test]
    fn kept_pictures_reach_the_model_as_notes_and_others_as_pictures() {
        let saved = gx_llm::SavedImage {
            id: "a".into(),
            name: "photo.png".into(),
            size: 2048,
            path: "/root/Downloads/photo.png".into(),
            computer: Some("pc".into()),
        };
        let kept = ContentBlock::Image { media_type: "image/png".into(), data: "AAAA".into(), file: Some(saved) };
        let bare = ContentBlock::Image { media_type: "image/png".into(), data: "BBBB".into(), file: None };
        let h = vec![(
            1,
            Message { role: Role::User, content: vec![kept, bare, ContentBlock::Text { text: "what is it?".into() }] },
        )];
        let m = request_messages(&None, &h, &HashMap::new());
        // The picture with no copy stays a picture; the kept one becomes a note after the text.
        assert!(matches!(&m[0].content[0], ContentBlock::Image { data, .. } if data == "BBBB"));
        assert_eq!(m[0].content.len(), 3);
        assert_eq!(
            m[0].text(),
            "what is it?[The user sent a picture: photo.png (image/png, 2.0 KB). It is saved on computer pc at /root/Downloads/photo.png; to look at it, open it with read_file.]"
        );
        // The stored block keeps the picture for the chat, and its copy.
        let back: ContentBlock = serde_json::from_value(serde_json::to_value(&h[0].1.content[0]).unwrap()).unwrap();
        assert!(matches!(back, ContentBlock::Image { file: Some(f), .. } if f.path == "/root/Downloads/photo.png"));
        let old: ContentBlock =
            serde_json::from_value(json!({ "type": "image", "media_type": "image/png", "data": "x" })).unwrap();
        assert!(matches!(old, ContentBlock::Image { file: None, .. }));
    }
}
