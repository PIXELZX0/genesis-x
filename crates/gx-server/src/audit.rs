use crate::auth::Actor;
use uuid::Uuid;

pub enum By<'a> {
    User(&'a Actor),
    Agent { id: Uuid, name: &'a str },
    System(&'a str),
}

/// Append an audit entry. Failures are logged, never surfaced to the caller.
pub async fn record(db: &sqlx::PgPool, org: Option<Uuid>, by: By<'_>, action: &str, target: &str) {
    let (ty, id, name, source) = match by {
        By::User(a) => (if a.key.is_some() { "key" } else { "user" }, Some(a.user_id), a.name.clone(), a.source()),
        By::Agent { id, name } => ("agent", Some(id), name.to_string(), "tool call"),
        By::System(name) => ("system", None, name.to_string(), "system"),
    };
    let res = sqlx::query(
        "INSERT INTO audit_log (org_id, actor_type, actor_id, actor_name, action, target, source) VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(org)
    .bind(ty)
    .bind(id)
    .bind(name)
    .bind(action)
    .bind(target)
    .bind(source)
    .execute(db)
    .await;
    if let Err(e) = res {
        tracing::warn!("audit log write failed: {e}");
    }
}
