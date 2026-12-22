//! The `schedules` tool: an agent with the `schedules` permission makes cron schedules
//! that run itself, and changes or deletes the ones it made. Schedules people made are
//! listed but left alone.
use super::tools::AgentRow;
use crate::{
    api::automation::{next_run, parse_cron},
    audit,
    state::AppState,
};
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

/// Schedules one agent may have made at a time.
const MAX_OWN: i64 = 20;
/// Shortest gap between two runs of a schedule an agent made.
const MIN_GAP_MINUTES: i64 = 5;
const MAX_PROMPT: usize = 20_000;

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "schedules".into(),
        description: format!(
            "Your cron schedules: each runs you with its prompt at the times its cron expression gives (5 fields: minute hour day-of-month month day-of-week, in UTC). \
             list shows them all; create makes one; update and delete change only schedules you made. Runs are unattended and start without this conversation: write the prompt so it is a complete task on its own, with the names, paths and places to report to that it needs. When someone gives a local time, convert it to UTC and tell them both. \
             Schedules you make run at most every {MIN_GAP_MINUTES} minutes; you may have {MAX_OWN}."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "create", "update", "delete"] },
                "id": { "type": "string", "description": "update/delete: the schedule's id, from list or create." },
                "name": { "type": "string", "description": "A short name, e.g. daily-report." },
                "cron": { "type": "string", "description": "e.g. `0 9 * * 1-5` for 09:00 UTC on weekdays." },
                "prompt": { "type": "string", "description": "What you are asked to do on each run." },
                "enabled": { "type": "boolean", "description": "Default true; false pauses the schedule." }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

/// Refuse expressions that fire more often than every few minutes.
fn check_cron(expr: &str) -> Result<(), String> {
    let s = parse_cron(expr)?;
    let times: Vec<_> = s.upcoming(chrono::Utc).take(4).collect();
    if times.is_empty() {
        return Err("this cron expression never runs".into());
    }
    if times.windows(2).any(|w| (w[1] - w[0]).num_minutes() < MIN_GAP_MINUTES) {
        return Err(format!("a schedule you make runs at most every {MIN_GAP_MINUTES} minutes"));
    }
    Ok(())
}

fn text(s: impl Into<String>) -> VmOutput {
    VmOutput::text(s)
}

pub async fn run(st: &AppState, agent: &AgentRow, session: Uuid, args: &Value) -> Result<VmOutput, String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let db = |e: sqlx::Error| format!("schedules failed: {e}");
    let by = audit::By::Agent { id: agent.id, name: &agent.name };
    match s("action").unwrap_or("list") {
        "list" => {
            type Row = (Uuid, String, String, String, bool, Option<chrono::DateTime<chrono::Utc>>, Option<Uuid>);
            let rows: Vec<Row> = sqlx::query_as(
                "SELECT id, name, cron, prompt, enabled, next_run_at, created_by_agent FROM schedules
                 WHERE agent_id = $1 ORDER BY created_at",
            )
            .bind(agent.id)
            .fetch_all(&st.db)
            .await
            .map_err(db)?;
            if rows.is_empty() {
                return Ok(text("You have no schedules."));
            }
            let mut out = String::from("Your schedules (times in UTC):\n");
            for (id, name, cron, prompt, enabled, next, by_agent) in rows {
                let prompt: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
                let short: String = prompt.chars().take(160).collect();
                out.push_str(&format!(
                    "- {name} · id {id} · `{cron}` · {} · next {} · {}\n  {short}{}\n",
                    if enabled { "on" } else { "paused" },
                    next.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "-".into()),
                    if by_agent == Some(agent.id) { "made by you" } else { "made by a person (read-only for you)" },
                    if prompt.chars().count() > 160 { "…" } else { "" },
                ));
            }
            Ok(text(out))
        }
        "create" => {
            let cron = s("cron").ok_or("cron is required")?;
            check_cron(cron)?;
            let prompt = s("prompt").ok_or("prompt is required")?;
            if prompt.len() > MAX_PROMPT {
                return Err(format!("the prompt is limited to {} KB", MAX_PROMPT / 1000));
            }
            let name: String = s("name").unwrap_or("schedule").chars().take(80).collect();
            let (own,): (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM schedules WHERE agent_id = $1 AND created_by_agent = $1")
                    .bind(agent.id)
                    .fetch_one(&st.db)
                    .await
                    .map_err(db)?;
            if own >= MAX_OWN {
                return Err(format!("you already made {MAX_OWN} schedules; update or delete one first"));
            }
            let id = Uuid::new_v4();
            let next = next_run(cron);
            // The person the agent was working for is recorded as the creator too.
            sqlx::query(
                "INSERT INTO schedules (id, agent_id, name, cron, prompt, enabled, next_run_at, created_by, created_by_agent)
                 SELECT $1, $2, $3, $4, $5, $6, $7, (SELECT created_by FROM sessions WHERE id = $8), $2",
            )
            .bind(id)
            .bind(agent.id)
            .bind(&name)
            .bind(cron)
            .bind(prompt)
            .bind(args["enabled"].as_bool().unwrap_or(true))
            .bind(next)
            .bind(session)
            .execute(&st.db)
            .await
            .map_err(db)?;
            audit::record(
                &st.db,
                Some(agent.org_id),
                by,
                "schedule.create",
                &format!("{} · {name} · {cron}", agent.name),
            )
            .await;
            Ok(text(format!(
                "Created schedule {name} (id {id}), `{cron}` UTC. Next run: {}.",
                next.map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string()).unwrap_or_else(|| "none".into())
            )))
        }
        action @ ("update" | "delete") => {
            let id: Uuid = s("id").and_then(|i| i.parse().ok()).ok_or("id is required: run list to see the ids")?;
            let row: Option<(String, Option<Uuid>)> =
                sqlx::query_as("SELECT name, created_by_agent FROM schedules WHERE id = $1 AND agent_id = $2")
                    .bind(id)
                    .bind(agent.id)
                    .fetch_optional(&st.db)
                    .await
                    .map_err(db)?;
            let (name, maker) = row.ok_or("you have no schedule with that id")?;
            if maker != Some(agent.id) {
                return Err(format!("{name} was made by a person; you may change only schedules you made"));
            }
            if action == "delete" {
                sqlx::query("DELETE FROM schedules WHERE id = $1").bind(id).execute(&st.db).await.map_err(db)?;
                audit::record(&st.db, Some(agent.org_id), by, "schedule.delete", &format!("{} · {name}", agent.name))
                    .await;
                return Ok(text(format!("Deleted schedule {name}.")));
            }
            let cron = s("cron");
            if let Some(c) = cron {
                check_cron(c)?;
            }
            let prompt = s("prompt");
            if prompt.is_some_and(|p| p.len() > MAX_PROMPT) {
                return Err(format!("the prompt is limited to {} KB", MAX_PROMPT / 1000));
            }
            let new_name: Option<String> = s("name").map(|n| n.chars().take(80).collect());
            sqlx::query(
                "UPDATE schedules SET name = COALESCE($2, name), cron = COALESCE($3, cron), prompt = COALESCE($4, prompt),
                        enabled = COALESCE($5, enabled), next_run_at = COALESCE($6, next_run_at) WHERE id = $1",
            )
            .bind(id)
            .bind(&new_name)
            .bind(cron)
            .bind(prompt)
            .bind(args["enabled"].as_bool())
            .bind(cron.and_then(next_run))
            .execute(&st.db)
            .await
            .map_err(db)?;
            audit::record(&st.db, Some(agent.org_id), by, "schedule.update", &format!("{} · {name}", agent.name)).await;
            Ok(text(format!("Updated schedule {}.", new_name.as_deref().unwrap_or(&name))))
        }
        other => Err(format!("unknown action {other:?}: use list, create, update or delete")),
    }
}

#[cfg(test)]
mod tests {
    use super::check_cron;

    #[test]
    fn limits_how_often() {
        assert!(check_cron("0 9 * * 1-5").is_ok());
        assert!(check_cron("*/5 * * * *").is_ok());
        assert!(check_cron("* * * * *").is_err());
        assert!(check_cron("*/2 * * * *").is_err());
        assert!(check_cron("nonsense").is_err());
    }
}
