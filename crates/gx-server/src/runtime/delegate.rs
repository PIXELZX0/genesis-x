//! Subagents: `delegate_task` hands a task to a fresh session of this agent or of
//! another agent it may delegate to. The subagent has its own context, limited tools and
//! budget, and its final reply becomes the call's result. Subagents cannot delegate again
//! and cannot wait for approvals.
//!
//! Of several started in one turn, the first to end hands the turn back to the parent. The
//! calls of the others are answered with [`STILL_WORKING`]; they go on, and their results
//! are kept in `sessions.report` until the parent's run takes them at its next step
//! ([`deliver`]). A run with nothing left to do waits for them ([`wait`]).
use super::{
    harness::{DEFAULT_DELEGATE_TURNS, UNLIMITED_TURNS},
    tools::AgentRow,
};
use crate::state::AppState;
use gx_llm::{ContentBlock, Message, Role, ToolResultPart, ToolSpec};
use gx_proto::vm::VmOutput;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const TOOL: &str = "delegate_task";

/// Subagents one session may run at the same time.
pub const MAX_PARALLEL: usize = 4;

/// What a subagent session is limited to, stored on the session.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Limits {
    pub tools: Vec<String>,
    /// -1 for no limit.
    pub max_turns: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_tokens: Option<u64>,
}

/// The agents this one may delegate to: itself first, then the configured ones.
pub async fn targets(st: &AppState, agent: &AgentRow) -> Vec<(Uuid, String, Vec<String>)> {
    let Some(d) = agent.harness().delegation else { return vec![] };
    let mut v = vec![(agent.id, agent.name.clone(), agent.tools.clone())];
    let others: Vec<(Uuid, String, Vec<String>)> = sqlx::query_as(
        "SELECT id, name, tools FROM agents WHERE org_id = $1 AND id = ANY($2) AND id <> $3 ORDER BY name",
    )
    .bind(agent.org_id)
    .bind(&d.agents)
    .bind(agent.id)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default();
    v.extend(others);
    v
}

/// The turns a subagent may take: what the agent's settings say, or fewer when the model
/// asks for fewer. Without a limit in the settings, the model does not set one either.
fn turns(cap: i32, asked: Option<u64>) -> i32 {
    if cap == UNLIMITED_TURNS {
        return UNLIMITED_TURNS;
    }
    asked.map_or(cap, |t| t.clamp(1, cap.max(1) as u64) as i32)
}

/// `cap`: the turns a subagent may take, or [`UNLIMITED_TURNS`].
pub fn spec(targets: &[(Uuid, String, Vec<String>)], cap: i32) -> ToolSpec {
    let others: Vec<String> = targets.iter().skip(1).map(|(_, n, t)| format!("{n} ({})", t.join(", "))).collect();
    let mut desc = format!(
        "Hand a self-contained task to a subagent with a fresh context and get its answer. Call it several times in one turn to work in parallel; at most {MAX_PARALLEL} run at once. You get the turn back as soon as one of them ends; the others go on, and each result comes to you in a message when it is there. The subagent cannot ask you questions, delegate again or wait for approvals.",
    );
    if !others.is_empty() {
        desc.push_str(&format!(" Besides yourself you may delegate to: {}.", others.join("; ")));
    }
    let mut input_schema = json!({
        "type": "object",
        "properties": {
            "task": { "type": "string", "description": "All the subagent sees. Write it as a brief for a capable colleague who knows nothing yet: the goal, the paths, names and constraints, what you already found out, what done looks like, and what to report back." },
            "agent": { "type": "string", "description": "Agent to delegate to; omit for a copy of yourself." },
            "tools": { "type": "array", "items": { "type": "string" }, "description": format!("Tool groups the subagent gets, of {}; omit for all the agent has.", super::tools::TOOL_GROUPS.join(", ")) },
            "step": { "type": "integer", "description": "The step of your plan (update_plan) this task carries out, counted from 1. It is marked in progress while the subagent works and done (or blocked) when it ends." }
        },
        "required": ["task"],
        "additionalProperties": false
    });
    if cap != UNLIMITED_TURNS {
        input_schema["properties"]["max_turns"] = json!({
            "type": "integer",
            "description": format!("Stop the subagent after this many model turns; at most {cap}, which is also what it gets when you leave this out."),
        });
    }
    ToolSpec { name: TOOL.into(), description: desc, input_schema }
}

/// Counts running subagents per parent session.
struct Slot(AppState, Uuid);

impl Slot {
    fn take(st: &AppState, parent: Uuid) -> Result<Self, String> {
        let mut g = st.runtime.delegates.lock().expect("lock");
        let n = g.entry(parent).or_insert(0);
        if *n >= MAX_PARALLEL {
            return Err(format!("at most {MAX_PARALLEL} subagents run at once; wait for one to finish"));
        }
        *n += 1;
        Ok(Slot(st.clone(), parent))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut g = self.0.runtime.delegates.lock().expect("lock");
        if let Some(n) = g.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                g.remove(&self.1);
            }
        }
    }
}

fn out(text: String, is_error: bool, data: Value) -> VmOutput {
    VmOutput { text, images: vec![], is_error, data: Some(data) }
}

/// The subagent already made for this call of the session's last turn: the call is being
/// made again after a restart of the server. Call ids may repeat between turns.
pub async fn earlier(st: &AppState, parent: Uuid, call_id: &str) -> Option<Uuid> {
    sqlx::query_scalar(
        "SELECT s.id FROM sessions s
         WHERE s.parent_session_id = $1 AND s.parent_tool_call_id = $2 AND s.kind = 'delegate'
           AND s.created_at >= (SELECT m.created_at FROM messages m
                                WHERE m.session_id = $1 AND m.role = 'assistant' ORDER BY m.id DESC LIMIT 1)
           AND EXISTS (SELECT 1 FROM messages m WHERE m.session_id = s.id)
         ORDER BY s.created_at DESC LIMIT 1",
    )
    .bind(parent)
    .bind(call_id)
    .fetch_optional(&st.db)
    .await
    .ok()
    .flatten()
}

/// Make the session of a new subagent, with its task.
async fn start(
    st: &AppState,
    agent: &AgentRow,
    parent: Uuid,
    call_id: &str,
    args: &Value,
) -> Result<(Uuid, String, Vec<String>, Slot), String> {
    let d = agent.harness().delegation.ok_or("this agent may not delegate tasks")?;
    let task = args.get("task").and_then(Value::as_str).unwrap_or("").trim();
    if task.is_empty() {
        return Err("task is required".into());
    }
    let targets = targets(st, agent).await;
    let want = args.get("agent").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let (target, target_name, target_tools) = match want {
        None => targets[0].clone(),
        Some(n) => targets.iter().find(|(_, name, _)| name == n).cloned().ok_or_else(|| {
            format!(
                "you may not delegate to {n:?}; choose one of: {}",
                targets.iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(", ")
            )
        })?,
    };
    let tools: Vec<String> = match args.get("tools").and_then(Value::as_array) {
        Some(a) => {
            let asked: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            if let Some(bad) = asked.iter().find(|t| !target_tools.iter().any(|x| x == *t)) {
                return Err(format!("{target_name} has no tool group {bad:?}; it has {}", target_tools.join(", ")));
            }
            target_tools.iter().filter(|t| asked.contains(&t.as_str())).cloned().collect()
        }
        None => target_tools.clone(),
    };
    let max_turns = turns(d.max_turns.unwrap_or(DEFAULT_DELEGATE_TURNS), args.get("max_turns").and_then(Value::as_u64));
    let limits = Limits { tools: tools.clone(), max_turns, session_tokens: d.session_tokens };
    if let Some(n) = args.get("step").and_then(Value::as_i64) {
        super::plan::check_step(st, parent, n).await?;
    }

    let slot = Slot::take(st, parent)?;

    let child = Uuid::new_v4();
    let title: String = task.chars().take(80).collect();
    sqlx::query(
        "INSERT INTO sessions (id, agent_id, org_id, kind, title, status, created_by, parent_session_id, parent_tool_call_id, limits)
         SELECT $1, $2, org_id, 'delegate', $3, 'queued', created_by, id, $5, $6 FROM sessions WHERE id = $4",
    )
    .bind(child)
    .bind(target)
    .bind(&title)
    .bind(parent)
    .bind(call_id)
    .bind(json!(limits))
    .execute(&st.db)
    .await
    .map_err(|e| format!("could not start the subagent: {e}"))?;
    let intro = if target == agent.id {
        format!("You are a subagent of {}, working on one part of its task.", agent.name)
    } else {
        format!("Agent {} delegated this task to you.", agent.name)
    };
    let prompt = format!(
        "{intro} Nobody reads your messages until you finish: do the task, then reply with the result it asks for. Your final message is returned as the result.\n\n<task>\n{task}\n</task>"
    );
    super::save_message(st, child, &Message::user_text(&prompt)).await.map_err(|e| e.to_string())?;
    Ok((child, target_name, tools, slot))
}

/// The delegate calls of one turn. The turn waits for the first subagent to end (and for
/// its other calls), not for all of them: the rest go on, and each reports when it ends.
pub struct Turn {
    /// Calls of other tools still running.
    others: AtomicUsize,
    /// A subagent of this turn ended.
    ended: AtomicBool,
    /// Answers the calls whose subagents still work. Also cancelled when a message
    /// interrupts the step: the subagents go on then too.
    release: CancellationToken,
}

impl Turn {
    pub fn new(others: usize, release: CancellationToken) -> Self {
        Self { others: AtomicUsize::new(others), ended: AtomicBool::new(false), release }
    }

    pub fn other_ended(&self) {
        self.others.fetch_sub(1, Ordering::SeqCst);
        self.check();
    }

    fn subagent_ended(&self) {
        self.ended.store(true, Ordering::SeqCst);
        self.check();
    }

    fn check(&self) {
        if self.ended.load(Ordering::SeqCst) && self.others.load(Ordering::SeqCst) == 0 {
            self.release.cancel();
        }
    }
}

/// The chats know this answer by its first sentence (web `DelegateCard`, iOS and Android).
const STILL_WORKING: &str = "This subagent is still working. Its result comes to you in a message as soon as it ends. Until then go on with what you have, but do not do its task yourself or hand it out again. If there is nothing to do before it ends, say in a sentence where things stand and end your turn: you go on when the next result is there.";

/// A subagent at work, and where its result goes.
struct Job {
    parent: Uuid,
    child: Uuid,
    call_id: String,
    agent: String,
    tools: Vec<String>,
    step: Option<i64>,
}

type Ended = Result<(), String>;

impl Job {
    fn data(&self) -> Value {
        json!({ "session": self.child, "agent": self.agent, "tools": self.tools })
    }

    /// Run the subagent on its own, so that it is finished properly whatever becomes of
    /// the call. Its result goes to the receiver (None when it stopped for a restart), or
    /// is stored for [`deliver`] when the call was answered before.
    fn go(self, st: &AppState, slot: Option<Slot>) -> oneshot::Receiver<Option<VmOutput>> {
        let (tx, rx) = oneshot::channel();
        // Stopping the parent stops the subagent; the subagent can also be stopped alone.
        let mut cancels = st.runtime.cancels.lock().expect("lock");
        let cancel = cancels.get(&self.parent).map(|t| t.child_token()).unwrap_or_default();
        cancels.insert(self.child, cancel.clone());
        drop(cancels);
        let st = st.clone();
        st.runtime.runs.clone().spawn(async move {
            let run = st.runtime.runs.spawn(super::run_child(st.clone(), self.child, cancel)).await;
            let ended = match run {
                Ok(Ok(true)) => Ok(()),
                Ok(Ok(false)) => {
                    let _ = tx.send(None);
                    return;
                }
                Ok(Err(e)) => Err(e),
                Err(e) => {
                    st.runtime.cancels.lock().expect("lock").remove(&self.child);
                    Err(e.to_string())
                }
            };
            drop(slot);
            let out = self.result(&st, ended).await;
            if let Err(Some(out)) = tx.send(Some(out)) {
                self.store(&st, &out).await;
            }
        });
        rx
    }

    /// What the parent is told about a subagent that ended; its plan step is marked.
    async fn result(&self, st: &AppState, ended: Ended) -> VmOutput {
        let (turns, tokens): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM messages WHERE session_id = $1 AND role = 'assistant'), input_tokens + output_tokens
             FROM sessions WHERE id = $1",
        )
        .bind(self.child)
        .fetch_one(&st.db)
        .await
        .unwrap_or((0, 0));
        let last = final_text(st, self.child).await;
        let mut data = self.data();
        data["turns"] = json!(turns);
        data["tokens"] = json!(tokens);
        if let Some(n) = self.step {
            let (status, note) = match &ended {
                Ok(()) => (super::plan::Status::Done, None),
                Err(e) => (super::plan::Status::Blocked, Some(format!("The subagent stopped: {e}"))),
            };
            super::plan::mark(st, self.parent, n, status, &self.call_id, note.as_deref()).await;
            data["step"] = json!(n);
        }
        let name = &self.agent;
        match ended {
            Ok(()) => out(
                format!(
                    "{name} finished in {turns} {} ({tokens} tokens).\n\n{}",
                    if turns == 1 { "turn" } else { "turns" },
                    if last.is_empty() { "(it gave no answer)" } else { &last }
                ),
                false,
                data,
            ),
            Err(e) => out(
                format!(
                    "The subagent ({name}) stopped without finishing: {e}.{}",
                    if last.is_empty() { String::new() } else { format!("\n\nIts last message:\n{last}") }
                ),
                true,
                data,
            ),
        }
    }

    /// Keep the result until the parent's run takes it.
    async fn store(&self, st: &AppState, out: &VmOutput) {
        let report = json!({ "text": out.text, "is_error": out.is_error });
        let r = sqlx::query("UPDATE sessions SET report = $2 WHERE id = $1")
            .bind(self.child)
            .bind(super::pg_json(&report).unwrap_or(report))
            .execute(&st.db)
            .await;
        if let Err(e) = r {
            tracing::warn!(session = %self.child, "storing a subagent's result: {e}");
        }
        st.runtime.reports.notify_waiters();
        st.runtime.emit(
            self.parent,
            json!({ "type": "delegate", "id": self.call_id, "session": self.child, "agent": self.agent }),
        );
    }
}

/// How a subagent's session that is not running any more ended.
fn ended(status: &str, error: Option<String>) -> Ended {
    if status == "error" {
        Err(error.unwrap_or_else(|| "it failed".into()))
    } else {
        Ok(())
    }
}

/// Run a `delegate_task` call: until its subagent ends, or until another subagent of the
/// turn ended and this one goes on by itself.
pub async fn run(
    st: &AppState,
    agent: &AgentRow,
    parent: Uuid,
    call_id: &str,
    args: &Value,
) -> Result<VmOutput, String> {
    let step = args.get("step").and_then(Value::as_i64);
    let turn = st.runtime.turns.lock().expect("lock").get(&parent).cloned();
    let (child, target_name, tools, slot, before) = match earlier(st, parent, call_id).await {
        Some(child) => {
            let (target_name, status, error, limits): (String, String, Option<String>, Option<Value>) = sqlx::query_as(
                "SELECT a.name, s.status, s.error, s.limits FROM sessions s JOIN agents a ON a.id = s.agent_id WHERE s.id = $1",
            )
            .bind(child)
            .fetch_one(&st.db)
            .await
            .map_err(|e| e.to_string())?;
            let tools =
                limits.and_then(|v| serde_json::from_value::<Limits>(v).ok()).map(|l| l.tools).unwrap_or_default();
            // It may have ended before the restart, with its result not saved.
            let before = (!matches!(status.as_str(), "running" | "queued")).then(|| ended(&status, error));
            (child, target_name, tools, Slot::take(st, parent)?, before)
        }
        None => {
            let (child, target_name, tools, slot) = start(st, agent, parent, call_id, args).await?;
            (child, target_name, tools, slot, None)
        }
    };
    let job = Job { parent, child, call_id: call_id.into(), agent: target_name, tools, step };
    let started = job.data();
    st.runtime.emit(parent, json!({ "type": "delegate", "id": call_id, "session": child, "agent": job.agent }));
    if let Some(n) = step {
        super::plan::mark(st, parent, n, super::plan::Status::InProgress, call_id, None).await;
    }

    let result = match before {
        Some(res) => Some(job.result(st, res).await),
        None => {
            let mut rx = job.go(st, Some(slot));
            let released = async {
                if let Some(t) = &turn {
                    t.release.cancelled().await;
                    // Stop ends the call itself, and the subagent.
                    let stopped = |c: &CancellationToken| c.is_cancelled();
                    if !st.runtime.cancels.lock().expect("lock").get(&parent).is_some_and(stopped) {
                        return;
                    }
                }
                std::future::pending::<()>().await
            };
            let r = tokio::select! {
                biased;
                r = &mut rx => r,
                _ = released => {
                    // From here on a result can no longer come through the channel, so it
                    // is either in there already or will be stored.
                    rx.close();
                    match rx.try_recv() {
                        Ok(r) => Ok(r),
                        Err(_) => {
                            sqlx::query("UPDATE sessions SET report_due = true WHERE id = $1")
                                .bind(child)
                                .execute(&st.db)
                                .await
                                .map_err(|e| e.to_string())?;
                            return Ok(out(STILL_WORKING.into(), false, started));
                        }
                    }
                }
            };
            r.map_err(|_| "the subagent was lost".to_string())?
        }
    };
    let Some(result) = result else {
        st.runtime.parked.lock().expect("lock").insert((parent, call_id.to_string()));
        let text = "The server is restarting; this subagent goes on afterwards.".to_string();
        return Ok(out(text, false, started));
    };
    if let Some(t) = &turn {
        t.subagent_ended();
    }
    Ok(result)
}

/// A subagent whose result the parent still has to get.
#[derive(sqlx::FromRow)]
struct Due {
    id: Uuid,
    parent_tool_call_id: Option<String>,
    agent: String,
    status: String,
    error: Option<String>,
    limits: Option<Value>,
}

/// The subagents of a session that go on by themselves and have no result yet.
async fn at_work(st: &AppState, parent: Uuid) -> Vec<Due> {
    sqlx::query_as(
        "SELECT s.id, s.parent_tool_call_id, a.name AS agent, s.status, s.error, s.limits
         FROM sessions s JOIN agents a ON a.id = s.agent_id
         WHERE s.parent_session_id = $1 AND s.report_due AND s.report IS NULL ORDER BY s.created_at",
    )
    .bind(parent)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default()
}

async fn job(st: &AppState, parent: Uuid, d: &Due) -> Job {
    let call_id = d.parent_tool_call_id.clone().unwrap_or_default();
    let step = super::plan::step_of(st, parent, &call_id).await;
    let limits = d.limits.clone().and_then(|v| serde_json::from_value::<Limits>(v).ok());
    Job {
        parent,
        child: d.id,
        call_id,
        agent: d.agent.clone(),
        tools: limits.map(|l| l.tools).unwrap_or_default(),
        step,
    }
}

/// Whether results of subagents are still to come.
pub async fn pending(st: &AppState, parent: Uuid) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sessions WHERE parent_session_id = $1 AND report_due)")
        .bind(parent)
        .fetch_one(&st.db)
        .await
        .unwrap_or(false)
}

/// Go on with the subagents a restart of the server stopped after their calls were
/// answered. Those running are left alone.
pub async fn resume(st: &AppState, parent: Uuid) {
    for d in at_work(st, parent).await {
        if st.runtime.cancels.lock().expect("lock").contains_key(&d.id) {
            continue;
        }
        let job = job(st, parent, &d).await;
        if matches!(d.status.as_str(), "running" | "queued") {
            let slot = Slot::take(st, parent).ok();
            drop(job.go(st, slot));
        } else {
            let out = job.result(st, ended(&d.status, d.error)).await;
            job.store(st, &out).await;
        }
    }
}

/// Stop the subagents of a session that go on by themselves.
pub async fn stop_all(st: &AppState, parent: Uuid) {
    for d in at_work(st, parent).await {
        if st.runtime.cancel(d.id) || !matches!(d.status.as_str(), "running" | "queued") {
            continue;
        }
        // Left by a restart.
        let _ = sqlx::query("UPDATE sessions SET status = 'idle' WHERE id = $1").bind(d.id).execute(&st.db).await;
        let job = job(st, parent, &d).await;
        let out = job.result(st, Err("it was stopped".into())).await;
        job.store(st, &out).await;
    }
}

/// Put the results that came in since into the conversation, as one message. They are
/// stored as results of the calls that started the subagents, so that the chat shows them
/// there; the model reads them as text (see [`late_results`]).
pub async fn deliver(st: &AppState, parent: Uuid) -> anyhow::Result<Option<(i64, Message)>> {
    let mut tx = st.db.begin().await?;
    let mut rows: Vec<(chrono::DateTime<chrono::Utc>, Option<String>, String, Value)> = sqlx::query_as(
        "UPDATE sessions SET report_due = false WHERE parent_session_id = $1 AND report_due AND report IS NOT NULL
         RETURNING updated_at, parent_tool_call_id, title, report",
    )
    .bind(parent)
    .fetch_all(&mut *tx)
    .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    rows.sort_by_key(|r| r.0);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE parent_session_id = $1 AND report_due")
        .bind(parent)
        .fetch_one(&mut *tx)
        .await?;
    let content = rows
        .into_iter()
        .map(|(_, call, title, report)| ContentBlock::ToolResult {
            tool_use_id: call.unwrap_or_default(),
            content: vec![ToolResultPart::Text { text: late(&title, left, report["text"].as_str().unwrap_or("")) }],
            is_error: report["is_error"] == true,
        })
        .collect();
    let m = Message { role: Role::User, content };
    let id: i64 = sqlx::query_scalar(
        "WITH s AS (UPDATE sessions SET updated_at = now() WHERE id = $1)
         INSERT INTO messages (session_id, role, content) VALUES ($1, 'user', $2) RETURNING id",
    )
    .bind(parent)
    .bind(super::pg_json(&m.content)?)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    st.runtime
        .emit(parent, json!({ "type": "message", "message": { "id": id, "role": m.role, "content": m.content } }));
    Ok(Some((id, m)))
}

/// A result that comes after its call was answered: which task it is of, and how many
/// are still to come. The chat leaves out the first paragraph of a result.
fn late(title: &str, left: i64, text: &str) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let left = match left {
        0 => "no other is still working".to_string(),
        1 => "1 other is still working".to_string(),
        n => format!("{n} others are still working"),
    };
    format!("Result of the subagent with the task \"{title}\" ({left}): {text}")
}

/// Turn results of calls that were answered before into text: a provider takes one
/// result for each call, right after it.
pub fn late_results(history: &mut [Message]) {
    let mut open: Vec<String> = Vec::new();
    for m in history {
        if m.role == Role::Assistant {
            open = m
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolUse { id, .. } => Some(id.clone()),
                    _ => None,
                })
                .collect();
            continue;
        }
        for b in &mut m.content {
            let ContentBlock::ToolResult { tool_use_id, content, .. } = b else { continue };
            if let Some(i) = open.iter().position(|id| id == tool_use_id) {
                open.remove(i);
                continue;
            }
            let text: Vec<&str> = content
                .iter()
                .filter_map(|p| match p {
                    ToolResultPart::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            *b = ContentBlock::Text { text: format!("<subagent_result>\n{}\n</subagent_result>", text.join("\n")) };
        }
    }
}

/// What ended a run's wait for its subagents.
pub enum Waited {
    /// A result, or a message from a person.
    News,
    Cancelled,
    /// The server is stopping.
    Parked,
}

/// Wait until a subagent's result or a message from a person is there to go on with.
pub async fn wait(st: &AppState, parent: Uuid, cancel: &CancellationToken) -> Waited {
    loop {
        let woken = st.runtime.reports.notified();
        tokio::pin!(woken);
        // Before looking, so that nothing is missed in between.
        woken.as_mut().enable();
        if at_work(st, parent).await.is_empty()
            || super::steer::has_pending(st, parent).await
            || arrived(st, parent).await
        {
            return Waited::News;
        }
        tokio::select! {
            _ = woken => {}
            _ = cancel.cancelled() => return Waited::Cancelled,
            _ = st.runtime.drain.cancelled() => return Waited::Parked,
            _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => resume(st, parent).await,
        }
    }
}

async fn arrived(st: &AppState, parent: Uuid) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sessions WHERE parent_session_id = $1 AND report_due AND report IS NOT NULL)",
    )
    .bind(parent)
    .fetch_one(&st.db)
    .await
    .unwrap_or(false)
}

/// The text of the session's last assistant message.
async fn final_text(st: &AppState, session: Uuid) -> String {
    let row: Option<(Value,)> = sqlx::query_as(
        "SELECT content FROM messages WHERE session_id = $1 AND role = 'assistant' ORDER BY id DESC LIMIT 1",
    )
    .bind(session)
    .fetch_optional(&st.db)
    .await
    .ok()
    .flatten();
    let blocks: Vec<ContentBlock> = row.and_then(|(v,)| serde_json::from_value(v).ok()).unwrap_or_default();
    blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_turn_limit_stays_none_whatever_the_model_asks() {
        assert_eq!(turns(UNLIMITED_TURNS, None), UNLIMITED_TURNS);
        assert_eq!(turns(UNLIMITED_TURNS, Some(10)), UNLIMITED_TURNS);
        assert_eq!(turns(30, None), 30);
        assert_eq!(turns(30, Some(10)), 10);
        assert_eq!(turns(30, Some(500)), 30);
        assert_eq!(turns(30, Some(0)), 1);
    }

    #[test]
    fn a_turn_is_released_by_the_first_subagent_once_other_calls_ended() {
        let t = Turn::new(1, CancellationToken::new());
        t.subagent_ended();
        assert!(!t.release.is_cancelled(), "a command still runs");
        t.other_ended();
        assert!(t.release.is_cancelled());
        let t = Turn::new(1, CancellationToken::new());
        t.other_ended();
        assert!(!t.release.is_cancelled(), "no subagent ended");
    }

    #[test]
    fn only_late_results_become_text() {
        let call = |id: &str| ContentBlock::ToolUse { id: id.into(), name: TOOL.into(), input: json!({}) };
        let result = |id: &str, t: &str| ContentBlock::ToolResult {
            tool_use_id: id.into(),
            content: vec![ToolResultPart::Text { text: t.into() }],
            is_error: false,
        };
        let user = |content| Message { role: Role::User, content };
        let mut h = vec![
            Message { role: Role::Assistant, content: vec![call("a"), call("b")] },
            user(vec![result("a", "A"), result("b", "still")]),
            user(vec![result("b", "B")]),
            // Some providers number calls per reply, so an id may come again.
            Message { role: Role::Assistant, content: vec![call("a")] },
            user(vec![result("a", "A2")]),
            // Its call was compacted away.
            user(vec![result("c", "C")]),
        ];
        late_results(&mut h);
        assert_eq!(h[1].content, vec![result("a", "A"), result("b", "still")]);
        assert_eq!(h[2].text(), "<subagent_result>\nB\n</subagent_result>");
        assert_eq!(h[4].content, vec![result("a", "A2")]);
        assert!(h[5].text().contains("\nC\n"));
    }

    #[test]
    fn a_late_result_names_its_task_in_the_first_paragraph() {
        let t = late("Read\n\nthe docs", 2, "Yuna finished in 1 turn (5 tokens).\n\nIt works.");
        let (head, answer) = t.split_once("\n\n").unwrap();
        assert!(head.contains("\"Read the docs\"") && head.contains("2 others are still working"), "{head}");
        assert_eq!(answer, "It works.");
    }

    #[test]
    fn the_model_is_offered_a_turn_limit_only_when_there_is_one() {
        let me = [(Uuid::nil(), "me".to_string(), vec!["shell".to_string()])];
        assert!(spec(&me, UNLIMITED_TURNS).input_schema["properties"].get("max_turns").is_none());
        let s = spec(&me, 12).input_schema;
        assert!(s["properties"]["max_turns"]["description"].as_str().unwrap().contains("at most 12"));
    }
}
