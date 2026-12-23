//! Schedules (cron) and webhooks: other ways to start an agent run.
use crate::{
    api::agents,
    audit::{self, By},
    auth::Actor,
    crypto::{sha256_hex, token},
    error::{bad, ApiResult, AppError},
    rbac::{org_access, Res},
    runtime,
    state::AppState,
};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;
use uuid::Uuid;

/// Parse a 5-field cron expression (min hour dom mon dow), as users write them.
pub fn parse_cron(expr: &str) -> Result<cron::Schedule, String> {
    let fields = expr.split_whitespace().count();
    let full = match fields {
        5 => format!("0 {expr}"),
        6 | 7 => expr.to_string(),
        _ => return Err("cron needs 5 fields: minute hour day-of-month month day-of-week".into()),
    };
    cron::Schedule::from_str(&full).map_err(|e| format!("invalid cron expression: {e}"))
}

pub fn next_run(expr: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    parse_cron(expr).ok()?.upcoming(chrono::Utc).next()
}

type SchedRow = (
    Uuid,
    Uuid,
    String,
    String,
    String,
    String,
    bool,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
);

const SCHED_SQL: &str = "SELECT s.id, s.agent_id, a.name, s.name, s.cron, s.prompt, s.enabled, s.next_run_at, s.last_run_at, s.last_session_id, ls.status, s.created_by_agent
    FROM schedules s JOIN agents a ON a.id = s.agent_id LEFT JOIN sessions ls ON ls.id = s.last_session_id";

fn sched_json(r: SchedRow) -> Value {
    json!({ "id": r.0, "agent_id": r.1, "agent": r.2, "name": r.3, "cron": r.4, "prompt": r.5, "enabled": r.6,
            "next_run_at": r.7, "last_run_at": r.8, "last_session_id": r.9, "last_status": r.10,
            "made_by_agent": r.11.is_some() })
}

pub async fn org_schedules(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let teams: Vec<Uuid> = acc.teams.keys().copied().collect();
    let rows: Vec<SchedRow> = sqlx::query_as(&format!("{SCHED_SQL} WHERE a.org_id = $1 AND ($2 OR a.team_id IS NULL OR a.team_id = ANY($3)) ORDER BY s.next_run_at NULLS LAST"))
        .bind(org)
        .bind(acc.all(Res::Agents))
        .bind(&teams)
        .fetch_all(&st.db)
        .await?;
    let hooks: Vec<(Uuid, Uuid, String, String, String, bool, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT w.id, w.agent_id, a.name, w.name, w.prompt_template, w.enabled, w.created_at FROM webhooks w JOIN agents a ON a.id = w.agent_id
         WHERE a.org_id = $1 AND ($2 OR a.team_id IS NULL OR a.team_id = ANY($3)) ORDER BY w.created_at",
    )
    .bind(org)
    .bind(acc.all(Res::Agents))
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let recent: Vec<(Uuid, String, String, String, String, chrono::DateTime<chrono::Utc>, i64)> = sqlx::query_as(
        "SELECT s.id, a.name, s.kind, s.title, s.status, s.updated_at, s.input_tokens + s.output_tokens FROM sessions s JOIN agents a ON a.id = s.agent_id
         WHERE s.org_id = $1 AND s.kind NOT IN ('chat', 'room', 'agent') AND ($2 OR a.team_id IS NULL OR a.team_id = ANY($3)) ORDER BY s.updated_at DESC LIMIT 30",
    )
    .bind(org)
    .bind(acc.all(Res::Agents))
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({
        "schedules": rows.into_iter().map(sched_json).collect::<Vec<_>>(),
        "webhooks": hooks.into_iter().map(|(id, aid, an, n, p, e, c)| json!({ "id": id, "agent_id": aid, "agent": an, "name": n, "prompt_template": p, "enabled": e, "created_at": c, "url": format!("{}/hooks/{id}", st.cfg.public_url.trim_end_matches('/')) })).collect::<Vec<_>>(),
        "runs": recent.into_iter().map(|(id, an, k, t, s, u, tok)| json!({ "session_id": id, "agent": an, "kind": k, "title": t, "status": s, "updated_at": u, "tokens": tok })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct SchedBody {
    name: Option<String>,
    cron: Option<String>,
    prompt: Option<String>,
    enabled: Option<bool>,
}

pub async fn create_schedule(
    State(st): State<AppState>,
    actor: Actor,
    Path(agent): Path<Uuid>,
    Json(b): Json<SchedBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, agent).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let cron = b.cron.as_deref().map(str::trim).ok_or_else(|| bad("cron is required"))?;
    parse_cron(cron).map_err(bad)?;
    let prompt = b.prompt.as_deref().filter(|p| !p.trim().is_empty()).ok_or_else(|| bad("prompt is required"))?;
    let name = b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("schedule");
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO schedules (id, agent_id, name, cron, prompt, enabled, next_run_at, created_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(id)
        .bind(agent)
        .bind(name)
        .bind(cron)
        .bind(prompt)
        .bind(b.enabled.unwrap_or(true))
        .bind(next_run(cron))
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "schedule.create", &format!("{} · {cron}", a.name)).await;
    Ok(Json(json!({ "id": id, "next_run_at": next_run(cron) })))
}

async fn sched_agent(
    st: &AppState,
    actor: &Actor,
    id: Uuid,
) -> ApiResult<(crate::runtime::tools::AgentRow, crate::rbac::Access)> {
    let (agent,): (Uuid,) = sqlx::query_as("SELECT agent_id FROM schedules WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("schedule".into()))?;
    let (a, acc) = agents::load(st, actor, agent).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    Ok((a, acc))
}

pub async fn update_schedule(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SchedBody>,
) -> ApiResult<Json<Value>> {
    sched_agent(&st, &actor, id).await?;
    if let Some(c) = &b.cron {
        parse_cron(c).map_err(bad)?;
    }
    sqlx::query(
        "UPDATE schedules SET name = COALESCE($2, name), cron = COALESCE($3, cron), prompt = COALESCE($4, prompt),
            enabled = COALESCE($5, enabled), next_run_at = COALESCE($6, next_run_at) WHERE id = $1",
    )
    .bind(id)
    .bind(b.name.as_deref().map(str::trim))
    .bind(b.cron.as_deref().map(str::trim))
    .bind(b.prompt.as_deref())
    .bind(b.enabled)
    .bind(b.cron.as_deref().and_then(next_run))
    .execute(&st.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_schedule(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, _) = sched_agent(&st, &actor, id).await?;
    sqlx::query("DELETE FROM schedules WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "schedule.delete", &a.name).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn run_schedule_now(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    let (a, _) = sched_agent(&st, &actor, id).await?;
    let (prompt,): (String,) =
        sqlx::query_as("SELECT prompt FROM schedules WHERE id = $1").bind(id).fetch_one(&st.db).await?;
    let sid = runtime::start_session(&st, a.id, a.org_id, "schedule", Some(actor.user_id), &prompt).await?;
    sqlx::query("UPDATE schedules SET last_run_at = now(), last_session_id = $2 WHERE id = $1")
        .bind(id)
        .bind(sid)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "session_id": sid })))
}

#[derive(Deserialize)]
pub struct HookBody {
    name: Option<String>,
    prompt_template: Option<String>,
}

pub async fn create_webhook(
    State(st): State<AppState>,
    actor: Actor,
    Path(agent): Path<Uuid>,
    Json(b): Json<HookBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = agents::load(&st, &actor, agent).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let tpl = b.prompt_template.unwrap_or_else(|| "A webhook was received with this payload:\n\n{{body}}".into());
    let secret = token("gxw_");
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO webhooks (id, agent_id, name, secret_hash, prompt_template, created_by) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(id)
        .bind(agent)
        .bind(b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("webhook"))
        .bind(sha256_hex(&secret))
        .bind(&tpl)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "webhook.create", &a.name).await;
    Ok(Json(json!({
        "id": id, "secret": secret,
        "url": format!("{}/hooks/{id}", st.cfg.public_url.trim_end_matches('/')),
        "note": "Send the secret in the X-GX-Secret header. It is shown only once.",
    })))
}

pub async fn delete_webhook(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (agent,): (Uuid,) = sqlx::query_as("SELECT agent_id FROM webhooks WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("webhook".into()))?;
    let (a, acc) = agents::load(&st, &actor, agent).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    sqlx::query("DELETE FROM webhooks WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "webhook.delete", &a.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// Fill `{{body}}` and `{{body.a.b}}` placeholders from the request payload.
pub fn render_template(tpl: &str, body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = rest[start + 2..start + end].trim();
        let val = if key == "body" {
            body.to_string()
        } else if let (Some(path), Some(v)) = (key.strip_prefix("body."), &parsed) {
            let found = path.split('.').try_fold(v, |cur, k| cur.get(k));
            match found {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => String::new(),
            }
        } else {
            rest[start..start + end + 2].to_string()
        };
        out.push_str(&val);
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out
}

/// Public endpoint: `POST /hooks/{id}` with header `X-GX-Secret`.
pub async fn receive(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let secret = headers.get("x-gx-secret").and_then(|v| v.to_str().ok()).ok_or(AppError::Unauthorized)?;
    let row: Option<(Uuid, Uuid, String, String, bool)> = sqlx::query_as(
        "SELECT a.id, a.org_id, w.name, w.prompt_template, w.enabled FROM webhooks w JOIN agents a ON a.id = w.agent_id WHERE w.id = $1 AND w.secret_hash = $2",
    )
    .bind(id)
    .bind(sha256_hex(secret))
    .fetch_optional(&st.db)
    .await?;
    let (agent, org, name, tpl, enabled) = row.ok_or(AppError::Unauthorized)?;
    if !enabled {
        return Err(AppError::Conflict("webhook is disabled".into()));
    }
    if body.len() > 256 * 1024 {
        return Err(bad("payload too large (max 256 KB)"));
    }
    let body = String::from_utf8_lossy(&body);
    let prompt = render_template(&tpl, &body);
    let sid = runtime::start_session(&st, agent, org, "webhook", None, &prompt).await?;
    audit::record(&st.db, Some(org), By::System(&format!("webhook {name}")), "webhook.run", &sid.to_string()).await;
    Ok(Json(json!({ "session_id": sid, "status": "queued" })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        let body = r#"{"repo":{"name":"gx"},"n":3}"#;
        assert_eq!(render_template("PR in {{ body.repo.name }} #{{body.n}}", body), "PR in gx #3");
        assert_eq!(render_template("raw: {{body}}", "x"), "raw: x");
        assert_eq!(render_template("{{other}} {{body.missing}}!", body), "{{other}} !");
    }

    #[test]
    fn cron_five_fields() {
        assert!(parse_cron("*/5 * * * *").is_ok());
        assert!(parse_cron("0 9 * * Mon-Fri").is_ok());
        assert!(parse_cron("bad").is_err());
        assert!(next_run("0 0 * * *").is_some());
    }
}
