//! Eval suites and runs (see `runtime::evals`), and exporting an agent's sessions as
//! JSON Lines.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::Res,
    runtime::{
        self,
        evals::{self, Case},
    },
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use gx_llm::{ContentBlock, Role, ToolResultPart};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

type Time = chrono::DateTime<chrono::Utc>;

pub async fn list(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    agents::load(&st, &actor, id).await?;
    let suites: Vec<(Uuid, String, Value, Time)> =
        sqlx::query_as("SELECT id, name, cases, updated_at FROM eval_suites WHERE agent_id = $1 ORDER BY name")
            .bind(id)
            .fetch_all(&st.db)
            .await?;
    let mut out = Vec::new();
    for (sid, name, cases, at) in suites {
        let last: Option<(Uuid, String, String, i32, i32, Time, Option<Time>)> = sqlx::query_as(
            "SELECT r.id, r.status, r.model, r.total,
                    CASE WHEN r.status = 'running' THEN (SELECT COUNT(*)::int FROM eval_results e WHERE e.run_id = r.id AND e.status = 'pass') ELSE r.passed END,
                    r.started_at, r.finished_at
             FROM eval_runs r WHERE r.suite_id = $1 ORDER BY r.started_at DESC LIMIT 1",
        )
        .bind(sid)
        .fetch_optional(&st.db)
        .await?;
        out.push(json!({
            "id": sid, "name": name, "cases": cases, "updated_at": at,
            "last_run": last.map(|(rid, status, model, total, passed, started, finished)| json!({
                "id": rid, "status": status, "model": model, "total": total, "passed": passed, "started_at": started, "finished_at": finished,
            })),
        }));
    }
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
pub struct SuiteBody {
    name: String,
    cases: Vec<Case>,
}

fn clean(mut b: SuiteBody) -> ApiResult<SuiteBody> {
    b.name = b.name.trim().to_string();
    for c in &mut b.cases {
        c.name = c.name.trim().to_string();
        for ch in &mut c.checks {
            ch.value = ch.value.trim().to_string();
        }
    }
    evals::validate(&b.name, &b.cases).map_err(bad)?;
    Ok(b)
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SuiteBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let b = clean(b)?;
    let sid = Uuid::new_v4();
    let n = sqlx::query("INSERT INTO eval_suites (id, agent_id, name, cases, created_by) VALUES ($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(sid)
        .bind(id)
        .bind(&b.name)
        .bind(json!(b.cases))
        .bind(actor.user_id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::Conflict(format!("this agent already has a suite named {}", b.name)));
    }
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.eval.create", &format!("{} · {}", a.name, b.name))
        .await;
    Ok(Json(json!({ "id": sid })))
}

/// The suite and its agent, for someone who may manage the agent.
async fn managed(st: &AppState, actor: &Actor, suite: Uuid) -> ApiResult<(runtime::tools::AgentRow, String)> {
    let (agent, name): (Uuid, String) = sqlx::query_as("SELECT agent_id, name FROM eval_suites WHERE id = $1")
        .bind(suite)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("suite".into()))?;
    let (a, acc) = agents::load(st, actor, agent).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    Ok((a, name))
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(sid): Path<Uuid>,
    Json(b): Json<SuiteBody>,
) -> ApiResult<Json<Value>> {
    let (a, _) = managed(&st, &actor, sid).await?;
    let b = clean(b)?;
    sqlx::query("UPDATE eval_suites SET name = $2, cases = $3, updated_at = now() WHERE id = $1")
        .bind(sid)
        .bind(&b.name)
        .bind(json!(b.cases))
        .execute(&st.db)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                AppError::Conflict(format!("this agent already has a suite named {}", b.name))
            }
            e => e.into(),
        })?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.eval.update", &format!("{} · {}", a.name, b.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(sid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, name) = managed(&st, &actor, sid).await?;
    sqlx::query("DELETE FROM eval_suites WHERE id = $1").bind(sid).execute(&st.db).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.eval.delete", &format!("{} · {name}", a.name)).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn start(State(st): State<AppState>, actor: Actor, Path(sid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, name) = managed(&st, &actor, sid).await?;
    let busy: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM eval_runs WHERE suite_id = $1 AND status = 'running')")
            .bind(sid)
            .fetch_one(&st.db)
            .await?;
    if busy {
        return Err(AppError::Conflict("this suite is running already".into()));
    }
    let run = evals::start(&st, sid, actor.user_id).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.eval.run", &format!("{} · {name}", a.name)).await;
    Ok(Json(json!({ "id": run })))
}

pub async fn runs(State(st): State<AppState>, actor: Actor, Path(sid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let agent: Uuid = sqlx::query_scalar("SELECT agent_id FROM eval_suites WHERE id = $1")
        .bind(sid)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("suite".into()))?;
    agents::load(&st, &actor, agent).await?;
    let rows: Vec<(Uuid, String, String, i32, i32, Time, Option<Time>)> = sqlx::query_as(
        "SELECT id, status, model, passed, total, started_at, finished_at FROM eval_runs WHERE suite_id = $1 ORDER BY started_at DESC LIMIT 20",
    )
    .bind(sid)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, status, model, passed, total, started, finished)| json!({
            "id": id, "status": status, "model": model, "passed": passed, "total": total, "started_at": started, "finished_at": finished,
        }))
        .collect::<Vec<_>>())))
}

pub async fn run(State(st): State<AppState>, actor: Actor, Path(rid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (sid, agent, suite, status, model, passed, total, started, finished): (
        Uuid,
        Uuid,
        String,
        String,
        String,
        i32,
        i32,
        Time,
        Option<Time>,
    ) = sqlx::query_as(
        "SELECT s.id, s.agent_id, s.name, r.status, r.model, r.passed, r.total, r.started_at, r.finished_at
             FROM eval_runs r JOIN eval_suites s ON s.id = r.suite_id WHERE r.id = $1",
    )
    .bind(rid)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("run".into()))?;
    agents::load(&st, &actor, agent).await?;
    type Row = (i32, String, Option<Uuid>, String, Value, Option<String>, Option<i64>, Option<i32>);
    let results: Vec<Row> = sqlx::query_as(
        "SELECT idx, name, session_id, status, checks, error, tokens, duration_ms FROM eval_results WHERE run_id = $1 ORDER BY idx",
    )
    .bind(rid)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({
        "id": rid, "suite": { "id": sid, "name": suite }, "status": status, "model": model, "passed": passed, "total": total,
        "started_at": started, "finished_at": finished,
        "results": results.into_iter().map(|(idx, name, session, status, checks, error, tokens, ms)| json!({
            "idx": idx, "name": name, "session_id": session, "status": status, "checks": checks, "error": error, "tokens": tokens, "duration_ms": ms,
        })).collect::<Vec<_>>(),
    })))
}

pub async fn cancel(State(st): State<AppState>, actor: Actor, Path(rid): Path<Uuid>) -> ApiResult<Json<Value>> {
    let sid: Uuid = sqlx::query_scalar("SELECT suite_id FROM eval_runs WHERE id = $1")
        .bind(rid)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("run".into()))?;
    managed(&st, &actor, sid).await?;
    sqlx::query("UPDATE eval_runs SET status = 'cancelled' WHERE id = $1 AND status = 'running'")
        .bind(rid)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---- Export ----

#[derive(Deserialize)]
pub struct ExportQuery {
    /// `openai` (chat messages with tool_calls) or `native` (stored content blocks).
    format: Option<String>,
    /// Only sessions that ended without an error.
    ok_only: Option<bool>,
    /// Sessions updated in the last this many days; all when left out.
    days: Option<i64>,
}

/// Content without image data.
fn strip_images(content: &[ContentBlock]) -> Value {
    json!(content
        .iter()
        .map(|b| match b {
            ContentBlock::Image { media_type, .. } => json!({ "type": "image", "media_type": media_type }),
            ContentBlock::ToolResult { tool_use_id, content, is_error } => json!({
                "type": "tool_result", "tool_use_id": tool_use_id, "is_error": is_error,
                "content": content.iter().map(|p| match p {
                    ToolResultPart::Text { text } => json!({ "type": "text", "text": text }),
                    ToolResultPart::Image { media_type, .. } => json!({ "type": "image", "media_type": media_type }),
                    ToolResultPart::File { name, media_type, size, .. } => json!({ "type": "file", "name": name, "media_type": media_type, "size": size }),
                }).collect::<Vec<_>>(),
            }),
            ContentBlock::Opaque { provider, .. } => json!({ "type": "opaque", "provider": provider }),
            b => serde_json::to_value(b).unwrap_or(Value::Null),
        })
        .collect::<Vec<_>>())
}

/// OpenAI chat messages: tool calls on assistant messages, results as `tool` messages.
fn openai_messages(system: &str, history: &[(i64, gx_llm::Message)]) -> Vec<Value> {
    let mut out = vec![json!({ "role": "system", "content": system })];
    for (_, m) in history {
        let text: Vec<String> = m
            .content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.clone()),
                ContentBlock::Image { .. } => Some("[image]".into()),
                ContentBlock::File { .. } => b.file_note(),
                _ => None,
            })
            .collect();
        match m.role {
            Role::Assistant => {
                let calls: Vec<Value> = m
                    .content
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::ToolUse { id, name, input } => Some(json!({
                            "id": id, "type": "function", "function": { "name": name, "arguments": input.to_string() },
                        })),
                        _ => None,
                    })
                    .collect();
                let mut msg = json!({ "role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text.join("\n")) } });
                if !calls.is_empty() {
                    msg["tool_calls"] = json!(calls);
                }
                out.push(msg);
            }
            Role::User => {
                for b in &m.content {
                    if let ContentBlock::ToolResult { tool_use_id, content, .. } = b {
                        let t: Vec<&str> = content
                            .iter()
                            .filter_map(|p| match p {
                                ToolResultPart::Text { text } => Some(text.as_str()),
                                ToolResultPart::Image { .. } => Some("[image]"),
                                ToolResultPart::File { .. } => None,
                            })
                            .collect();
                        out.push(json!({ "role": "tool", "tool_call_id": tool_use_id, "content": t.join("\n") }));
                    }
                }
                if !text.is_empty() {
                    out.push(json!({ "role": "user", "content": text.join("\n") }));
                }
            }
        }
    }
    out
}

pub async fn export(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    let (a, acc) = agents::load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let openai = match q.format.as_deref().unwrap_or("openai") {
        "openai" => true,
        "native" => false,
        _ => return Err(bad("format must be openai or native")),
    };
    type Row = (Uuid, String, String, String, Option<String>, Option<String>, i64, i64, Option<Uuid>, Time, Time);
    let sessions: Vec<Row> = sqlx::query_as(
        "SELECT id, kind, title, status, error, memory_snapshot, input_tokens, output_tokens, parent_session_id, created_at, updated_at
         FROM sessions s WHERE agent_id = $1
           AND (kind NOT IN ('chat', 'room', 'agent') OR created_by = $2 OR $3)
           AND ($4::bigint IS NULL OR updated_at > now() - make_interval(days => $4::int))
           AND (NOT $5 OR (error IS NULL AND status = 'idle'))
           AND EXISTS (SELECT 1 FROM messages m WHERE m.session_id = s.id)
         ORDER BY created_at LIMIT 5000",
    )
    .bind(id)
    .bind(actor.user_id)
    .bind(acc.is_admin())
    .bind(q.days)
    .bind(q.ok_only.unwrap_or(false))
    .fetch_all(&st.db)
    .await?;
    let mut body = String::new();
    for (sid, kind, title, status, error, memory, input, output, parent, created, updated) in sessions {
        let history = runtime::load_history(&st, sid).await?;
        let system = [a.system_prompt.trim(), memory.as_deref().unwrap_or("").trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        let meta = json!({
            "session_id": sid, "agent": { "id": a.id, "name": a.name }, "model": a.model, "kind": kind, "title": title,
            "status": status, "error": error, "created_at": created, "updated_at": updated, "parent_session_id": parent,
            "usage": { "input_tokens": input, "output_tokens": output },
        });
        let line = if openai {
            json!({ "messages": openai_messages(&system, &history), "metadata": meta })
        } else {
            let calls: Vec<(String, String, Option<String>, bool, Option<i32>, Time)> = sqlx::query_as(
                "SELECT t.id, t.name, v.name, t.is_error, t.duration_ms, t.started_at FROM tool_calls t
                 LEFT JOIN vms v ON v.id = t.vm_id WHERE t.session_id = $1 ORDER BY t.started_at",
            )
            .bind(sid)
            .fetch_all(&st.db)
            .await?;
            let mut v = meta;
            v["system"] = json!(system);
            v["messages"] = json!(history
                .iter()
                .map(|(mid, m)| json!({ "id": mid, "role": m.role, "content": strip_images(&m.content) }))
                .collect::<Vec<_>>());
            v["tool_calls"] = json!(calls
                .into_iter()
                .map(|(cid, name, vm, err, ms, at)| json!({ "id": cid, "name": name, "computer": vm, "is_error": err, "duration_ms": ms, "started_at": at }))
                .collect::<Vec<_>>());
            v
        };
        body.push_str(&line.to_string());
        body.push('\n');
    }
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.export", &a.name).await;
    let file = format!("{}-runs.jsonl", a.name.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_"));
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-ndjson".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\"")),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gx_llm::Message;

    #[test]
    fn openai_format_puts_results_in_tool_messages() {
        let h = vec![
            (1, Message::user_text("list files")),
            (
                2,
                Message {
                    role: Role::Assistant,
                    content: vec![
                        ContentBlock::Text { text: "Looking.".into() },
                        ContentBlock::ToolUse {
                            id: "c1".into(),
                            name: "bash".into(),
                            input: json!({ "command": "ls" }),
                        },
                    ],
                },
            ),
            (
                3,
                Message {
                    role: Role::User,
                    content: vec![ContentBlock::ToolResult {
                        tool_use_id: "c1".into(),
                        content: vec![ToolResultPart::Text { text: "a.txt".into() }],
                        is_error: false,
                    }],
                },
            ),
            (4, Message { role: Role::Assistant, content: vec![ContentBlock::Text { text: "One file.".into() }] }),
        ];
        let m = openai_messages("sys", &h);
        assert_eq!(m.len(), 5);
        assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"], json!("{\"command\":\"ls\"}"));
        assert_eq!(m[3], json!({ "role": "tool", "tool_call_id": "c1", "content": "a.txt" }));
        assert_eq!(m[4]["content"], json!("One file."));
    }
}
