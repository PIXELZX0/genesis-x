//! Mail servers: the system one (system administrators) that the server sends password
//! resets and invitations through, and each organization's, that agents send through.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    mail::{self, Outgoing, Smtp, SmtpInput},
    rbac::{org_access, Perm},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;
use uuid::Uuid;

fn require_su(actor: &Actor) -> ApiResult<()> {
    if actor.is_superadmin && actor.key.is_none() {
        Ok(())
    } else {
        Err(AppError::Forbidden("only system administrators manage system email".into()))
    }
}

#[derive(Deserialize, Default)]
pub struct TestBody {
    /// Where the test goes; your own address when left out.
    to: Option<String>,
}

/// Send a test message and report how it went (a failure is a result, not an error).
async fn send_test(smtp: &Smtp, to: &str, server: &str, headers: &HeaderMap) -> Value {
    let (subject, text) = mail::test_mail(mail::lang(headers), server);
    let started = Instant::now();
    match smtp.send(&Outgoing { to: vec![to.into()], subject, text, ..Default::default() }).await {
        Ok(()) => json!({ "ok": true, "to": to, "latency_ms": started.elapsed().as_millis() as u64 }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn test_to(actor: &Actor, b: &TestBody) -> ApiResult<String> {
    let to = b.to.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&actor.email).to_string();
    mail::address(&to).map_err(bad)?;
    Ok(to)
}

// ---- System mail ----

/// `GET /api/system/email`
pub async fn get_system(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let row: Option<(String, i32, String, Option<String>, bool, String, Option<String>, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            "SELECT host, port, security, username, password_enc IS NOT NULL, from_address, from_name, updated_at FROM system_smtp",
        )
        .fetch_optional(&st.db)
        .await?;
    Ok(Json(match row {
        None => json!({ "configured": false, "public_url": st.cfg.public_url }),
        Some((host, port, security, username, has_password, from_address, from_name, at)) => json!({
            "configured": true, "host": host, "port": port, "security": security, "username": username,
            "has_password": has_password, "from_address": from_address, "from_name": from_name,
            "updated_at": at, "public_url": st.cfg.public_url,
        }),
    }))
}

/// `PUT /api/system/email`: set up or change the system mail server.
pub async fn put_system(State(st): State<AppState>, actor: Actor, Json(b): Json<SmtpInput>) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let c = b.check()?;
    let pw = c.password.clone().map(|p| p.map(|p| st.crypto.seal(p.as_bytes())));
    sqlx::query(
        "INSERT INTO system_smtp (id, host, port, security, username, password_enc, from_address, from_name, updated_by)
         VALUES (TRUE, $1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (id) DO UPDATE SET host = $1, port = $2, security = $3, username = $4,
             password_enc = CASE WHEN $9 THEN $5 ELSE system_smtp.password_enc END,
             from_address = $6, from_name = $7, updated_by = $8, updated_at = now()",
    )
    .bind(&c.host)
    .bind(c.port as i32)
    .bind(c.security.as_str())
    .bind(&c.username)
    .bind(pw.clone().flatten())
    .bind(&c.from_address)
    .bind(&c.from_name)
    .bind(actor.user_id)
    .bind(pw.is_some())
    .execute(&st.db)
    .await?;
    audit::record(&st.db, None, By::User(&actor), "system.email", &format!("{}:{}", c.host, c.port)).await;
    get_system(State(st), actor).await
}

/// `DELETE /api/system/email`: stop sending mail.
pub async fn delete_system(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    sqlx::query("DELETE FROM system_smtp").execute(&st.db).await?;
    audit::record(&st.db, None, By::User(&actor), "system.email.delete", "").await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/system/email/test`
pub async fn test_system(
    State(st): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Json(b): Json<TestBody>,
) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let smtp = mail::system(&st).await?.ok_or_else(|| bad("set up the mail server first"))?;
    let to = test_to(&actor, &b)?;
    Ok(Json(send_test(&smtp, &to, &format!("{}:{}", smtp.host, smtp.port), &headers).await))
}

// ---- Organization mail servers ----

#[derive(Deserialize)]
pub struct ServerBody {
    name: Option<String>,
    allowed_recipients: Option<Vec<String>>,
    /// Whether agents may read the mailbox over IMAP; left out keeps it as it is.
    reading: Option<bool>,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_security: Option<String>,
    #[serde(flatten)]
    smtp: SmtpInput,
}

/// Where the mailbox is read (host, port, security); `None` is not read.
type Reading = Option<(String, i32, &'static str)>;

/// The IMAP settings to store, or `None` when the body leaves reading as it is. Reading
/// logs in with the sending login, so it needs a username and a password.
fn reading(b: &ServerBody, c: &mail::Checked, has_password: bool) -> ApiResult<Option<Reading>> {
    match b.reading {
        None => Ok(None),
        Some(false) => Ok(Some(None)),
        Some(true) => {
            if c.username.is_none() || !(has_password || matches!(c.password, Some(Some(_)))) {
                return Err(bad("reading mail logs in with the server's username and password; enter both"));
            }
            let host = b.imap_host.as_deref().map(str::trim).filter(|h| !h.is_empty()).unwrap_or(&c.host).to_string();
            if host.contains(['/', ' ', ':']) && !host.starts_with('[') {
                return Err(bad("enter only the IMAP host name, such as imap.example.com, and the port separately"));
            }
            let security = mail::Security::parse(b.imap_security.as_deref().unwrap_or("tls"))
                .ok_or_else(|| bad("IMAP security must be tls, starttls or none"))?;
            let port = b.imap_port.filter(|p| *p > 0).unwrap_or(security.imap_port());
            Ok(Some(Some((host, port as i32, security.as_str()))))
        }
    }
}

#[derive(sqlx::FromRow)]
struct ListRow {
    id: Uuid,
    name: String,
    host: String,
    port: i32,
    security: String,
    username: Option<String>,
    has_password: bool,
    from_address: String,
    from_name: Option<String>,
    allowed_recipients: Vec<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    agent_count: i64,
    mailbox: Option<String>,
    mail_host_id: Option<Uuid>,
    host_name: Option<String>,
    host_kind: Option<String>,
    imap_host: Option<String>,
    imap_port: Option<i32>,
    imap_security: Option<String>,
}

/// `GET /api/orgs/{org}/mail-servers`
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<ListRow> = sqlx::query_as(
        "SELECT m.id, m.name, m.host, m.port, m.security, m.username, m.password_enc IS NOT NULL AS has_password,
                m.from_address, m.from_name, m.allowed_recipients, m.created_at,
                (SELECT COUNT(*) FROM agents a WHERE a.mail_server_id = m.id) AS agent_count, m.mailbox, m.mail_host_id,
                h.name AS host_name, h.kind AS host_kind,
                m.imap_host, m.imap_port, m.imap_security
         FROM mail_servers m LEFT JOIN mail_hosts h ON h.id = m.mail_host_id WHERE m.org_id = $1 ORDER BY m.created_at",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|r| json!({
            "id": r.id, "name": r.name, "host": r.host, "port": r.port, "security": r.security, "username": r.username,
            "has_password": r.has_password, "from_address": r.from_address, "from_name": r.from_name,
            "allowed_recipients": r.allowed_recipients, "created_at": r.created_at, "agent_count": r.agent_count,
            "mailbox": r.mailbox,
            "mail_host": r.mail_host_id.map(|id| json!({ "id": id, "name": r.host_name, "kind": r.host_kind })),
            "imap": r.imap_host.map(|h| json!({ "host": h, "port": r.imap_port, "security": r.imap_security })),
        }))
        .collect::<Vec<_>>())))
}

fn allowed_list(b: &ServerBody) -> ApiResult<Option<Vec<String>>> {
    b.allowed_recipients.as_deref().map(mail::normalize_allowed).transpose().map_err(bad)
}

fn name_taken(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => bad("a mail server with this name already exists"),
        e => e.into(),
    }
}

/// `POST /api/orgs/{org}/mail-servers`
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<ServerBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let name = b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad("name is required"))?;
    let c = b.smtp.check()?;
    let allowed = allowed_list(&b)?.unwrap_or_default();
    let imap = reading(&b, &c, false)?.flatten();
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mail_servers (id, org_id, name, host, port, security, username, password_enc, from_address, from_name,
                                   allowed_recipients, created_by, imap_host, imap_port, imap_security)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
    )
    .bind(id)
    .bind(org)
    .bind(name)
    .bind(&c.host)
    .bind(c.port as i32)
    .bind(c.security.as_str())
    .bind(&c.username)
    .bind(c.password.flatten().map(|p| st.crypto.seal(p.as_bytes())))
    .bind(&c.from_address)
    .bind(&c.from_name)
    .bind(&allowed)
    .bind(actor.user_id)
    .bind(imap.as_ref().map(|i| &i.0))
    .bind(imap.as_ref().map(|i| i.1))
    .bind(imap.as_ref().map(|i| i.2))
    .execute(&st.db)
    .await
    .map_err(name_taken)?;
    audit::record(&st.db, Some(org), By::User(&actor), "mail_server.create", name).await;
    Ok(Json(json!({ "id": id })))
}

async fn org_of(st: &AppState, id: Uuid) -> ApiResult<(Uuid, String)> {
    let (org, name, _, _) = org_mailbox(st, id).await?;
    Ok((org, name))
}

async fn org_mailbox(st: &AppState, id: Uuid) -> ApiResult<(Uuid, String, Option<String>, Option<Uuid>)> {
    sqlx::query_as("SELECT org_id, name, mailbox, mail_host_id FROM mail_servers WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("mail server".into()))
}

/// `PATCH /api/mail-servers/{id}`: replaces the settings; a missing password or
/// allow-list keeps the stored one.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ServerBody>,
) -> ApiResult<Json<Value>> {
    let (org, old) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let name = b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&old).to_string();
    let c = b.smtp.check()?;
    let allowed = allowed_list(&b)?;
    let has_password: bool = sqlx::query_scalar("SELECT password_enc IS NOT NULL FROM mail_servers WHERE id = $1")
        .bind(id)
        .fetch_one(&st.db)
        .await?;
    let imap = reading(&b, &c, has_password && !matches!(c.password, Some(None)))?;
    let pw = c.password.clone().map(|p| p.map(|p| st.crypto.seal(p.as_bytes())));
    sqlx::query(
        "UPDATE mail_servers SET name = $2, host = $3, port = $4, security = $5, username = $6,
             password_enc = CASE WHEN $7 THEN $8 ELSE password_enc END, from_address = $9, from_name = $10,
             allowed_recipients = COALESCE($11, allowed_recipients),
             imap_host = CASE WHEN $12 THEN $13 ELSE imap_host END,
             imap_port = CASE WHEN $12 THEN $14 ELSE imap_port END,
             imap_security = CASE WHEN $12 THEN $15 ELSE imap_security END
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&c.host)
    .bind(c.port as i32)
    .bind(c.security.as_str())
    .bind(&c.username)
    .bind(pw.is_some())
    .bind(pw.flatten())
    .bind(&c.from_address)
    .bind(&c.from_name)
    .bind(allowed)
    .bind(imap.is_some())
    .bind(imap.as_ref().and_then(|i| i.as_ref().map(|i| i.0.clone())))
    .bind(imap.as_ref().and_then(|i| i.as_ref().map(|i| i.1)))
    .bind(imap.as_ref().and_then(|i| i.as_ref().map(|i| i.2)))
    .execute(&st.db)
    .await
    .map_err(name_taken)?;
    audit::record(&st.db, Some(org), By::User(&actor), "mail_server.update", &name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
pub struct DeleteQuery {
    /// Also delete the mailbox the server was made for on its mail host, with its mail.
    #[serde(default)]
    mailbox: bool,
}

/// `DELETE /api/mail-servers/{id}`: agents that used it can no longer send email.
pub async fn delete(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<DeleteQuery>,
) -> ApiResult<Json<Value>> {
    let (org, name, mailbox, host) = org_mailbox(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    if let (true, Some(address)) = (q.mailbox, &mailbox) {
        super::mail_hosts::delete_mailbox(&st, host, address).await?;
        audit::record(&st.db, Some(org), By::User(&actor), "mail_host.mailbox.delete", address).await;
    }
    sqlx::query("DELETE FROM mail_servers WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "mail_server.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/mail-servers/{id}/test`
pub async fn test(
    State(st): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(b): Json<TestBody>,
) -> ApiResult<Json<Value>> {
    let (org, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let s = mail::server(&st, id).await?.ok_or_else(|| AppError::NotFound("mail server".into()))?;
    let to = test_to(&actor, &b)?;
    Ok(Json(send_test(&s.smtp, &to, &s.name, &headers).await))
}

/// `POST /api/mail-servers/{id}/test-reading`: logs in over IMAP and lists the folders
/// (a failure is a result, not an error).
pub async fn test_reading(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let s = mail::server(&st, id).await?.ok_or_else(|| AppError::NotFound("mail server".into()))?;
    let imap = s.imap.ok_or_else(|| bad("reading is not turned on for this mail server"))?;
    let started = Instant::now();
    Ok(Json(match crate::imap::check(&imap).await {
        Ok(n) => json!({ "ok": true, "folders": n, "latency_ms": started.elapsed().as_millis() as u64 }),
        Err(e) => json!({ "ok": false, "error": e }),
    }))
}
