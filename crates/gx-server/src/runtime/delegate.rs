//! Subagents: `delegate_task` hands a task to a fresh session of this agent or of
//! another agent it may delegate to. The subagent runs inside the parent's tool call
//! with its own context, limited tools and budget, and its final reply becomes the
//! call's result. Subagents cannot delegate again and cannot wait for approvals.
use super::{
    harness::{DEFAULT_DELEGATE_TURNS, UNLIMITED_TURNS},
    tools::AgentRow,
};
use crate::state::AppState;
use gx_llm::{ContentBlock, Message, ToolSpec};
use gx_proto::vm::VmOutput;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
        "Hand a self-contained task to a subagent with a fresh context and wait for its answer. Call it several times in one turn to work in parallel; at most {MAX_PARALLEL} run at once. The subagent cannot ask you questions, delegate again or wait for approvals.",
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
struct Slot<'a>(&'a AppState, Uuid);

impl<'a> Slot<'a> {
    fn take(st: &'a AppState, parent: Uuid) -> Result<Self, String> {
        let mut g = st.runtime.delegates.lock().expect("lock");
        let n = g.entry(parent).or_insert(0);
        if *n >= MAX_PARALLEL {
            return Err(format!("at most {MAX_PARALLEL} subagents run at once; wait for one to finish"));
        }
        *n += 1;
        Ok(Slot(st, parent))
    }
}

impl Drop for Slot<'_> {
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
async fn start<'a>(
    st: &'a AppState,
    agent: &AgentRow,
    parent: Uuid,
    call_id: &str,
    args: &Value,
) -> Result<(Uuid, String, Vec<String>, Slot<'a>), String> {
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

pub async fn run(
    st: &AppState,
    agent: &AgentRow,
    parent: Uuid,
    call_id: &str,
    args: &Value,
) -> Result<VmOutput, String> {
    let step = args.get("step").and_then(Value::as_i64);
    let (child, target_name, tools, _slot, finished) = match earlier(st, parent, call_id).await {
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
            let finished = match status.as_str() {
                "running" | "queued" => None,
                "error" => Some(Err(error.unwrap_or_else(|| "it failed".into()))),
                _ => Some(Ok(true)),
            };
            let slot = Slot::take(st, parent)?;
            (child, target_name, tools, slot, finished)
        }
        None => {
            let (child, target_name, tools, slot) = start(st, agent, parent, call_id, args).await?;
            (child, target_name, tools, slot, None)
        }
    };
    let started = json!({ "session": child, "agent": target_name, "tools": tools });
    st.runtime.emit(parent, json!({ "type": "delegate", "id": call_id, "session": child, "agent": target_name }));
    if let Some(n) = step {
        super::plan::mark(st, parent, n, super::plan::Status::InProgress, call_id, None).await;
    }

    let res = match finished {
        Some(res) => res,
        None => {
            // Stopping the parent stops the subagent; the subagent can also be stopped alone.
            let parent_token = st.runtime.cancels.lock().expect("lock").get(&parent).cloned();
            let cancel = parent_token.map(|t| t.child_token()).unwrap_or_else(CancellationToken::new);
            st.runtime.cancels.lock().expect("lock").insert(child, cancel.clone());
            // Spawned so that the subagent's session is finished properly even when the
            // parent's call is dropped (cancelled).
            st.runtime.runs.spawn(super::run_child(st.clone(), child, cancel)).await.map_err(|e| e.to_string())?
        }
    };
    if res == Ok(false) {
        st.runtime.parked.lock().expect("lock").insert((parent, call_id.to_string()));
        let text = "The server is restarting; this subagent goes on afterwards.".to_string();
        return Ok(out(text, false, started));
    }

    let (turns, tokens): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM messages WHERE session_id = $1 AND role = 'assistant'), input_tokens + output_tokens
         FROM sessions WHERE id = $1",
    )
    .bind(child)
    .fetch_one(&st.db)
    .await
    .unwrap_or((0, 0));
    let last = final_text(st, child).await;
    let mut data = started;
    data["turns"] = json!(turns);
    data["tokens"] = json!(tokens);
    if let Some(n) = step {
        let (status, note) = match &res {
            Ok(_) => (super::plan::Status::Done, None),
            Err(e) => (super::plan::Status::Blocked, Some(format!("The subagent stopped: {e}"))),
        };
        super::plan::mark(st, parent, n, status, call_id, note.as_deref()).await;
        data["step"] = json!(n);
    }
    Ok(match res {
        Ok(_) => out(
            format!(
                "{target_name} finished in {turns} {} ({tokens} tokens).\n\n{}",
                if turns == 1 { "turn" } else { "turns" },
                if last.is_empty() { "(it gave no answer)" } else { &last }
            ),
            false,
            data,
        ),
        Err(e) => out(
            format!(
                "The subagent ({target_name}) stopped without finishing: {e}.{}",
                if last.is_empty() { String::new() } else { format!("\n\nIts last message:\n{last}") }
            ),
            true,
            data,
        ),
    })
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
    fn the_model_is_offered_a_turn_limit_only_when_there_is_one() {
        let me = [(Uuid::nil(), "me".to_string(), vec!["shell".to_string()])];
        assert!(spec(&me, UNLIMITED_TURNS).input_schema["properties"].get("max_turns").is_none());
        let s = spec(&me, 12).input_schema;
        assert!(s["properties"]["max_turns"]["description"].as_str().unwrap().contains("at most 12"));
    }
}
