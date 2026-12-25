//! Background jobs: cron schedules and housekeeping.
use crate::{api::automation::next_run, audit, runtime, state::AppState};
use std::time::Duration;
use uuid::Uuid;

pub fn spawn(st: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(10));
        loop {
            tick.tick().await;
            if let Err(e) = run_due(&st).await {
                tracing::error!("scheduler: {e:#}");
            }
            if let Err(e) = housekeeping(&st).await {
                tracing::error!("housekeeping: {e:#}");
            }
            if let Err(e) = runtime::approvals::expire_due(&st).await {
                tracing::error!("expiring approvals: {e:#}");
            }
            if let Err(e) = runtime::auto_review::run_due(&st).await {
                tracing::error!("review agents: {e:#}");
            }
            if let Err(e) = crate::widgets::run_due(&st).await {
                tracing::error!("widget refreshes: {e:#}");
            }
        }
    });
}

async fn run_due(st: &AppState) -> anyhow::Result<()> {
    // Claim due schedules atomically by moving next_run_at forward first.
    let due: Vec<(Uuid, Uuid, Uuid, String, String, String)> = sqlx::query_as(
        "SELECT s.id, a.id, a.org_id, a.name, s.cron, s.prompt FROM schedules s JOIN agents a ON a.id = s.agent_id
         WHERE s.enabled AND s.next_run_at <= now() FOR UPDATE OF s SKIP LOCKED",
    )
    .fetch_all(&st.db)
    .await?;
    for (id, agent, org, agent_name, cron, prompt) in due {
        sqlx::query("UPDATE schedules SET next_run_at = $2, last_run_at = now() WHERE id = $1")
            .bind(id)
            .bind(next_run(&cron))
            .execute(&st.db)
            .await?;
        match runtime::start_session(st, agent, org, "schedule", None, &prompt).await {
            Ok(sid) => {
                sqlx::query("UPDATE schedules SET last_session_id = $2 WHERE id = $1")
                    .bind(id)
                    .bind(sid)
                    .execute(&st.db)
                    .await?;
            }
            Err(e) => {
                tracing::warn!(schedule = %id, "could not start scheduled run: {e}");
                audit::record(
                    &st.db,
                    Some(org),
                    audit::By::System("scheduler"),
                    "schedule.failed",
                    &format!("{agent_name}: {e}"),
                )
                .await;
            }
        }
    }
    Ok(())
}

async fn housekeeping(st: &AppState) -> anyhow::Result<()> {
    let online = st.hub.online();
    sqlx::query("UPDATE nodes SET status = 'offline' WHERE status = 'online' AND NOT (id = ANY($1))")
        .bind(&online)
        .execute(&st.db)
        .await?;
    sqlx::query("DELETE FROM user_sessions WHERE expires_at < now()").execute(&st.db).await?;
    sqlx::query("DELETE FROM provider_usage WHERE at < now() - interval '35 days'").execute(&st.db).await?;
    crate::api::attachments::sweep(st).await?;
    crate::api::attachments::sweep_buckets(st).await?;
    crate::api::attachments::start_return(st);
    crate::transfer::sweep(st).await?;
    Ok(())
}
