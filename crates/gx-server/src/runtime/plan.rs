//! Plans: the agent sets the goal of a session and breaks it into steps with
//! `update_plan`, and keeps their status current as it works. People see the plan as a
//! checklist next to the conversation. A step handed to a subagent (`delegate_task`
//! with `step`) is marked in progress when the subagent starts and done or blocked
//! when it ends.
use crate::state::AppState;
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

pub const TOOL: &str = "update_plan";
const MAX_STEPS: usize = 30;
const MAX_GOAL: usize = 300;
const MAX_TITLE: usize = 200;
const MAX_NOTE: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    InProgress,
    Done,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub title: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The `delegate_task` call working on this step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub goal: String,
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn done(&self) -> usize {
        self.steps.iter().filter(|s| s.status == Status::Done).count()
    }

    /// One line for the model: how far along it is and what comes next.
    pub fn summary(&self) -> String {
        let mut s = format!("{} of {} steps done.", self.done(), self.steps.len());
        let titles = |st: Status| -> Vec<String> {
            self.steps
                .iter()
                .enumerate()
                .filter(|(_, x)| x.status == st)
                .map(|(i, x)| format!("{}. {}", i + 1, x.title))
                .collect()
        };
        let (doing, blocked) = (titles(Status::InProgress), titles(Status::Blocked));
        if !doing.is_empty() {
            s.push_str(&format!(" In progress: {}.", doing.join("; ")));
        }
        if !blocked.is_empty() {
            s.push_str(&format!(" Blocked: {}.", blocked.join("; ")));
        }
        if let Some((i, next)) = self.steps.iter().enumerate().find(|(_, x)| x.status == Status::Pending) {
            if doing.is_empty() {
                s.push_str(&format!(" Next: {}. {}.", i + 1, next.title));
            }
        } else if doing.is_empty() && blocked.is_empty() {
            s.push_str(" Every step is done: check the goal is met, then report.");
        }
        s
    }
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.into(),
        description: "Set the goal of this task and the steps to reach it, and keep their status current. The person sees the plan as a checklist while you work. Pass the whole plan each time: mark a step in_progress when you begin it and done as soon as it is finished and checked, not several at the end, and change the steps when you learn more. A step a subagent works on (delegate_task with `step`) is updated for you.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "goal": { "type": "string", "description": "What the task is for, in one sentence." },
                "steps": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "A short, concrete step." },
                            "status": { "type": "string", "enum": ["pending", "in_progress", "done", "blocked"] },
                            "note": { "type": "string", "description": "Optional: why it is blocked, or what came of it." }
                        },
                        "required": ["title", "status"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["goal", "steps"],
            "additionalProperties": false
        }),
    }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "…"
    }
}

/// The plan the model sent, checked. Steps keep the subagent call of the step they
/// replace when the title stays the same.
pub fn parse(args: &Value, old: Option<&Plan>) -> Result<Plan, String> {
    let goal = args.get("goal").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if goal.is_empty() {
        return Err("goal is required: say in one sentence what the task is for".into());
    }
    let raw = args.get("steps").and_then(Value::as_array).ok_or("steps is required")?;
    if raw.is_empty() {
        return Err("give at least one step".into());
    }
    if raw.len() > MAX_STEPS {
        return Err(format!("at most {MAX_STEPS} steps; group smaller ones together"));
    }
    let mut steps = Vec::with_capacity(raw.len());
    for (i, s) in raw.iter().enumerate() {
        let title = s.get("title").and_then(Value::as_str).map(str::trim).unwrap_or("");
        if title.is_empty() {
            return Err(format!("step {} has no title", i + 1));
        }
        let status: Status = serde_json::from_value(s.get("status").cloned().unwrap_or(json!("pending")))
            .map_err(|_| format!("step {}: status is pending, in_progress, done or blocked", i + 1))?;
        let note = s.get("note").and_then(Value::as_str).map(|n| clip(n, MAX_NOTE)).filter(|n| !n.is_empty());
        let title = clip(title, MAX_TITLE);
        let call = old.and_then(|o| o.steps.get(i)).filter(|o| o.title == title).and_then(|o| o.call.clone());
        steps.push(Step { title, status, note, call });
    }
    Ok(Plan { goal: clip(goal, MAX_GOAL), steps })
}

pub async fn get(st: &AppState, session: Uuid) -> Option<Plan> {
    let v: Option<Value> = sqlx::query_scalar("SELECT plan FROM sessions WHERE id = $1")
        .bind(session)
        .fetch_optional(&st.db)
        .await
        .ok()
        .flatten()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
}

fn emit(st: &AppState, session: Uuid, plan: &Plan) {
    st.runtime.emit(session, json!({ "type": "plan", "plan": plan }));
}

pub async fn run(st: &AppState, session: Uuid, args: &Value) -> Result<VmOutput, String> {
    let old = get(st, session).await;
    let plan = parse(args, old.as_ref())?;
    sqlx::query("UPDATE sessions SET plan = $2 WHERE id = $1")
        .bind(session)
        .bind(json!(plan))
        .execute(&st.db)
        .await
        .map_err(|e| format!("could not save the plan: {e}"))?;
    emit(st, session, &plan);
    let text = format!("Plan saved. {}", plan.summary());
    Ok(VmOutput {
        text,
        images: vec![],
        is_error: false,
        data: Some(json!({ "done": plan.done(), "total": plan.steps.len() })),
    })
}

/// Check that `step` (1-based) names a step of the session's plan, for `delegate_task`.
pub async fn check_step(st: &AppState, session: Uuid, step: i64) -> Result<(), String> {
    let plan = get(st, session).await.ok_or("you have no plan: make one with update_plan, or leave step out")?;
    if step < 1 || step as usize > plan.steps.len() {
        return Err(format!("your plan has steps 1 to {}; step {step} is not one of them", plan.steps.len()));
    }
    Ok(())
}

/// The step (1-based) the `delegate_task` call `call` works on.
pub async fn step_of(st: &AppState, session: Uuid, call: &str) -> Option<i64> {
    let plan = get(st, session).await?;
    plan.steps.iter().position(|s| s.call.as_deref() == Some(call)).map(|i| i as i64 + 1)
}

/// Set one step's status (and the subagent call working on it), in one statement so
/// subagents finishing together do not overwrite each other.
pub async fn mark(st: &AppState, session: Uuid, step: i64, status: Status, call: &str, note: Option<&str>) {
    let mut patch = json!({ "status": status, "call": call });
    if let Some(n) = note {
        patch["note"] = json!(clip(n, MAX_NOTE));
    }
    let i = (step - 1) as i32;
    let row: Option<Value> = sqlx::query_scalar(
        "UPDATE sessions SET plan = jsonb_set(plan, ARRAY['steps', $2::int::text], (plan->'steps'->$2::int) || $3::jsonb)
         WHERE id = $1 AND plan->'steps'->$2::int IS NOT NULL RETURNING plan",
    )
    .bind(session)
    .bind(i)
    .bind(patch)
    .fetch_optional(&st.db)
    .await
    .ok()
    .flatten();
    if let Some(plan) = row.and_then(|v| serde_json::from_value::<Plan>(v).ok()) {
        emit(st, session, &plan);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_keeps_calls() {
        let args = json!({ "goal": " Ship it ", "steps": [
            { "title": "Read", "status": "done" },
            { "title": "Port", "status": "in_progress", "note": "" },
            { "title": "Test", "status": "pending" }
        ]});
        let mut p = parse(&args, None).unwrap();
        assert_eq!(p.goal, "Ship it");
        assert_eq!(p.done(), 1);
        assert_eq!(p.steps[1].note, None);
        p.steps[1].call = Some("call_1".into());
        p.steps[2].call = Some("call_2".into());
        let again = json!({ "goal": "Ship it", "steps": [
            { "title": "Read", "status": "done" },
            { "title": "Port", "status": "done" },
            { "title": "Test everything", "status": "pending" }
        ]});
        let q = parse(&again, Some(&p)).unwrap();
        assert_eq!(q.steps[1].call.as_deref(), Some("call_1"));
        assert_eq!(q.steps[2].call, None, "a renamed step loses its call");
    }

    #[test]
    fn rejects_bad_plans() {
        assert!(parse(&json!({ "goal": "", "steps": [{ "title": "a", "status": "done" }] }), None).is_err());
        assert!(parse(&json!({ "goal": "g", "steps": [] }), None).is_err());
        assert!(parse(&json!({ "goal": "g", "steps": [{ "title": "a", "status": "started" }] }), None).is_err());
        assert!(parse(&json!({ "goal": "g", "steps": [{ "title": " ", "status": "done" }] }), None).is_err());
        let many: Vec<Value> = (0..31).map(|i| json!({ "title": format!("s{i}"), "status": "pending" })).collect();
        assert!(parse(&json!({ "goal": "g", "steps": many }), None).is_err());
    }

    #[test]
    fn summary_says_what_is_next() {
        let p = |s: &[(&str, Status)]| Plan {
            goal: "g".into(),
            steps: s.iter().map(|(t, st)| Step { title: t.to_string(), status: *st, note: None, call: None }).collect(),
        };
        assert_eq!(p(&[("a", Status::Done), ("b", Status::Pending)]).summary(), "1 of 2 steps done. Next: 2. b.");
        assert_eq!(
            p(&[("a", Status::InProgress), ("b", Status::Blocked)]).summary(),
            "0 of 2 steps done. In progress: 1. a. Blocked: 2. b."
        );
        assert!(p(&[("a", Status::Done)]).summary().contains("Every step is done"));
    }
}
