//! Tool calls waiting for a person. A turn with a call the policy says to ask about
//! stops before running any of its calls: the session becomes `waiting` and frees its
//! worker. Deciding every pending call (or letting it expire) queues the session again,
//! and the run executes the approved calls and answers the others with an error.
use crate::{audit, state::AppState};
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

pub struct Ask {
    pub tool_call_id: String,
    pub tool: String,
    pub input: Value,
    pub rule: String,
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub status: String,
    pub note: Option<String>,
    pub by: Option<String>,
}

pub async fn create(
    st: &AppState,
    org: Uuid,
    agent: Uuid,
    session: Uuid,
    asks: &[Ask],
    timeout_mins: u32,
) -> anyhow::Result<()> {
    for a in asks {
        let id = Uuid::new_v4();
        let expires: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
            "INSERT INTO approvals (id, org_id, agent_id, session_id, tool_call_id, tool, input, rule, expires_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8, now() + make_interval(mins => $9))
             ON CONFLICT (session_id, tool_call_id) DO UPDATE SET status = 'pending', decided_by = NULL,
                 decided_at = NULL, note = NULL, rule = EXCLUDED.rule, expires_at = EXCLUDED.expires_at
             RETURNING expires_at",
        )
        .bind(id)
        .bind(org)
        .bind(agent)
        .bind(session)
        .bind(&a.tool_call_id)
        .bind(&a.tool)
        .bind(&a.input)
        .bind(&a.rule)
        .bind(timeout_mins as i32)
        .fetch_one(&st.db)
        .await?;
        st.runtime.emit(
            session,
            json!({ "type": "approval", "approval": {
                "id": id, "tool_call_id": a.tool_call_id, "tool": a.tool, "rule": a.rule,
                "status": "pending", "expires_at": expires,
            }}),
        );
    }
    Ok(())
}

/// Decisions recorded for these tool calls of a session.
pub async fn for_calls(st: &AppState, session: Uuid, ids: &[String]) -> anyhow::Result<HashMap<String, Decision>> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT a.tool_call_id, a.status, a.note, u.name FROM approvals a LEFT JOIN users u ON u.id = a.decided_by
         WHERE a.session_id = $1 AND a.tool_call_id = ANY($2)",
    )
    .bind(session)
    .bind(ids)
    .fetch_all(&st.db)
    .await?;
    Ok(rows.into_iter().map(|(id, status, note, by)| (id, Decision { status, note, by })).collect())
}

/// The tool result text for a call that will not run.
pub fn refusal(d: &Decision, timeout_mins: u32) -> String {
    let note = d.note.as_deref().map(|n| format!(": {n}")).unwrap_or_default();
    match d.status.as_str() {
        "denied" => format!("{} denied this call{note}", d.by.as_deref().unwrap_or("A person")),
        "expired" if timeout_mins == 1 => "Nobody approved this call within a minute, so it did not run.".into(),
        "expired" => format!("Nobody approved this call within {timeout_mins} minutes, so it did not run."),
        _ => "This call was not approved.".into(),
    }
}

/// Queue a waiting session again once none of its calls are pending.
pub async fn resume_if_ready(st: &AppState, session: Uuid) -> anyhow::Result<bool> {
    let pending: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM approvals WHERE session_id = $1 AND status = 'pending')")
            .bind(session)
            .fetch_one(&st.db)
            .await?;
    if pending {
        return Ok(false);
    }
    let waiting: bool = sqlx::query_scalar("SELECT status = 'waiting' FROM sessions WHERE id = $1")
        .bind(session)
        .fetch_optional(&st.db)
        .await?
        .unwrap_or(false);
    if waiting {
        super::enqueue(st, session).await?;
    }
    Ok(waiting)
}

/// Decide one approval. Returns its session and tool call, or None when it was no
/// longer pending.
pub async fn decide(
    st: &AppState,
    id: Uuid,
    approve: bool,
    by: Option<Uuid>,
    note: Option<&str>,
) -> anyhow::Result<Option<(Uuid, String)>> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE approvals SET status = $2, decided_by = $3, decided_at = now(), note = $4
         WHERE id = $1 AND status = 'pending' RETURNING session_id, tool_call_id",
    )
    .bind(id)
    .bind(if approve { "approved" } else { "denied" })
    .bind(by)
    .bind(note.map(str::trim).filter(|n| !n.is_empty()))
    .fetch_optional(&st.db)
    .await?;
    if let Some((session, call)) = &row {
        st.runtime.emit(
            *session,
            json!({ "type": "approval_decided", "id": id, "tool_call_id": call, "status": if approve { "approved" } else { "denied" } }),
        );
        resume_if_ready(st, *session).await?;
    }
    Ok(row)
}

/// Deny every pending call of a session (the person sent a message or cancelled instead).
pub async fn deny_pending(st: &AppState, session: Uuid, by: Option<Uuid>, note: &str) -> anyhow::Result<u64> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "UPDATE approvals SET status = 'denied', decided_by = $2, decided_at = now(), note = $3
         WHERE session_id = $1 AND status = 'pending' RETURNING id, tool_call_id",
    )
    .bind(session)
    .bind(by)
    .bind(note)
    .fetch_all(&st.db)
    .await?;
    for (id, call) in &rows {
        st.runtime
            .emit(session, json!({ "type": "approval_decided", "id": id, "tool_call_id": call, "status": "denied" }));
    }
    Ok(rows.len() as u64)
}

/// Expire approvals past their deadline and resume their sessions.
pub async fn expire_due(st: &AppState) -> anyhow::Result<()> {
    let rows: Vec<(Uuid, Uuid, String, Uuid, String)> = sqlx::query_as(
        "UPDATE approvals a SET status = 'expired', decided_at = now()
         FROM agents g WHERE a.status = 'pending' AND a.expires_at < now() AND g.id = a.agent_id
         RETURNING a.id, a.session_id, a.tool_call_id, a.org_id, g.name || ' · ' || a.tool",
    )
    .fetch_all(&st.db)
    .await?;
    let mut sessions: Vec<Uuid> = Vec::new();
    for (id, session, call, org, what) in rows {
        st.runtime
            .emit(session, json!({ "type": "approval_decided", "id": id, "tool_call_id": call, "status": "expired" }));
        audit::record(&st.db, Some(org), audit::By::System("approvals"), "approval.expire", &what).await;
        if !sessions.contains(&session) {
            sessions.push(session);
        }
    }
    for s in sessions {
        resume_if_ready(st, s).await?;
    }
    Ok(())
}
