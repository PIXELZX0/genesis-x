//! Steering: messages a person sends while a run is going. They wait in the
//! session's inbox and reach the model at the next step (after the current model
//! response or tool calls), or right away when they interrupt the step.
use crate::state::AppState;
use gx_llm::ContentBlock;
use serde_json::{json, Value};
use uuid::Uuid;

/// Put a message in the inbox; with `interrupt`, stop the current step for it.
pub async fn queue(
    st: &AppState,
    session: Uuid,
    content: &[ContentBlock],
    interrupt: bool,
    by: Option<Uuid>,
) -> anyhow::Result<i64> {
    let (id, at): (i64, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "INSERT INTO session_inbox (session_id, content, interrupt, created_by) VALUES ($1, $2, $3, $4) RETURNING id, created_at",
    )
    .bind(session)
    .bind(super::pg_json(content)?)
    .bind(interrupt)
    .bind(by)
    .fetch_one(&st.db)
    .await?;
    st.runtime.emit(
        session,
        json!({ "type": "steer", "item": { "id": id, "content": content, "interrupt": interrupt, "created_at": at } }),
    );
    if interrupt {
        st.runtime.interrupt(session);
    }
    // The run may be waiting for its subagents.
    st.runtime.reports.notify_waiters();
    Ok(id)
}

/// Mark what waits as interrupting and stop the current step for it.
pub async fn interrupt(st: &AppState, session: Uuid) -> anyhow::Result<bool> {
    let n = sqlx::query("UPDATE session_inbox SET interrupt = true WHERE session_id = $1 AND delivered_at IS NULL")
        .bind(session)
        .execute(&st.db)
        .await?
        .rows_affected();
    Ok(n > 0 && st.runtime.interrupt(session))
}

pub async fn has_pending(st: &AppState, session: Uuid) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM session_inbox WHERE session_id = $1 AND delivered_at IS NULL)")
        .bind(session)
        .fetch_one(&st.db)
        .await
        .unwrap_or(false)
}

/// Take everything waiting, oldest first, as the content of one user message.
pub async fn take(st: &AppState, session: Uuid) -> anyhow::Result<Vec<ContentBlock>> {
    let mut rows: Vec<(i64, Value)> = sqlx::query_as(
        "UPDATE session_inbox SET delivered_at = now() WHERE session_id = $1 AND delivered_at IS NULL RETURNING id, content",
    )
    .bind(session)
    .fetch_all(&st.db)
    .await?;
    if rows.is_empty() {
        return Ok(vec![]);
    }
    rows.sort_by_key(|r| r.0);
    st.runtime.emit(session, json!({ "type": "steer_delivered", "ids": rows.iter().map(|r| r.0).collect::<Vec<_>>() }));
    let mut out = Vec::new();
    for (_, v) in rows {
        out.extend(serde_json::from_value::<Vec<ContentBlock>>(v)?);
    }
    Ok(out)
}

/// After a run ends, send what is still waiting as a new message (a new run).
pub async fn deliver_leftover(st: &AppState, session: Uuid) -> anyhow::Result<()> {
    let content = take(st, session).await?;
    if !content.is_empty() {
        super::submit(st, session, content).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    Ok(())
}

/// After Stop, keep what waits as a message in the conversation without starting a
/// run: nothing the person wrote is lost, and nothing runs they did not ask for.
pub async fn park(st: &AppState, session: Uuid) -> anyhow::Result<()> {
    let content = take(st, session).await?;
    if !content.is_empty() {
        super::save_message(st, session, &gx_llm::Message { role: gx_llm::Role::User, content }).await?;
    }
    Ok(())
}

/// What waits, for the panel.
pub async fn pending(st: &AppState, session: Uuid) -> anyhow::Result<Vec<Value>> {
    let rows: Vec<(i64, Value, bool, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT id, content, interrupt, created_at FROM session_inbox WHERE session_id = $1 AND delivered_at IS NULL ORDER BY id",
    )
    .bind(session)
    .fetch_all(&st.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, content, interrupt, at)| json!({ "id": id, "content": content, "interrupt": interrupt, "created_at": at }))
        .collect())
}
