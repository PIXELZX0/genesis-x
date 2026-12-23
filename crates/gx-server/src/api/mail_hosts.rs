//! An organization's mail hosts (Mailcow, Mailu), and mailboxes Genesis X creates on them.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    mail,
    mailhost::{self, Host, Kind},
    rbac::{org_access, Perm},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

type Row = (Uuid, String, String, String, String, i32, String, chrono::DateTime<chrono::Utc>, i64);

fn row_json((id, name, kind, url, smtp_host, smtp_port, smtp_security, at, mailboxes): Row) -> Value {
    json!({
        "id": id, "name": name, "kind": kind, "url": url, "smtp_host": smtp_host, "smtp_port": smtp_port,
        "smtp_security": smtp_security, "created_at": at, "mailboxes": mailboxes,
    })
}

const SELECT: &str = "SELECT h.id, h.name, h.kind, h.url, h.smtp_host, h.smtp_port, h.smtp_security, h.created_at,
        (SELECT COUNT(*) FROM mail_servers m WHERE m.mail_host_id = h.id) FROM mail_hosts h";

/// `GET /api/orgs/{org}/mail-hosts`
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<Row> = sqlx::query_as(&format!("{SELECT} WHERE h.org_id = $1 ORDER BY h.created_at"))
        .bind(org)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(json!(rows.into_iter().map(row_json).collect::<Vec<_>>())))
}

async fn one(st: &AppState, id: Uuid) -> ApiResult<Value> {
    let row: Row = sqlx::query_as(&format!("{SELECT} WHERE h.id = $1"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("mail host".into()))?;
    Ok(row_json(row))
}

#[derive(Deserialize)]
pub struct HostBody {
    name: Option<String>,
    kind: Option<String>,
    url: Option<String>,
    /// Left out (or empty) on a change to keep the saved key.
    api_key: Option<String>,
    /// Left out (or empty) for the API's host.
    smtp_host: Option<String>,
    /// 587 (STARTTLS) when left out; 465 is TLS.
    smtp_port: Option<u16>,
}

/// The settings of a new or changed host, checked against the server before saving.
struct Checked {
    name: String,
    host: Host,
    domains: Vec<mailhost::Domain>,
}

async fn check(b: HostBody, old: Option<(String, Host)>) -> ApiResult<Checked> {
    let name = b
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .or_else(|| old.as_ref().map(|(n, _)| n.clone()))
        .ok_or_else(|| bad("name is required"))?;
    let kind = match b.kind.as_deref() {
        Some(k) => Kind::parse(k).ok_or_else(|| bad(format!("unknown kind {k:?}: use mailcow or mailu")))?,
        None => old.as_ref().map(|(_, h)| h.kind).ok_or_else(|| bad("kind is required: mailcow or mailu"))?,
    };
    let url = match (b.url.as_deref(), &old) {
        (Some(u), _) => mailhost::base_url(u).map_err(bad)?,
        (None, Some((_, h))) => mailhost::base_url(&h.url).map_err(bad)?,
        (None, None) => return Err(bad("url is required")),
    };
    let key = match (b.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()), &old) {
        (Some(k), _) => k.to_string(),
        (None, Some((_, h))) => h.key().to_string(),
        (None, None) => return Err(bad("the API key is required")),
    };
    let smtp_host = match b.smtp_host.as_deref().map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) if h.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) => h.to_lowercase(),
        Some(h) => return Err(bad(format!("{h:?} is not a host name"))),
        None => url.host_str().unwrap_or_default().to_string(),
    };
    let smtp_port = b.smtp_port.unwrap_or(587);
    if smtp_port == 0 {
        return Err(bad("the SMTP port must be 1-65535"));
    }
    let host = Host::new(kind, &url, key, smtp_host, smtp_port);
    let domains = host.domains().await.map_err(bad)?;
    Ok(Checked { name, host, domains })
}

fn name_taken(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => bad("a mail host with this name already exists"),
        e => e.into(),
    }
}

/// `POST /api/orgs/{org}/mail-hosts`: connect a host. The key is tried first, and
/// nothing is saved when the server refuses it.
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<HostBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let c = check(b, None).await?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mail_hosts (id, org_id, name, kind, url, api_key_enc, smtp_host, smtp_port, smtp_security, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(org)
    .bind(&c.name)
    .bind(c.host.kind.as_str())
    .bind(&c.host.url)
    .bind(st.crypto.seal(c.host.key().as_bytes()))
    .bind(&c.host.smtp_host)
    .bind(c.host.smtp_port as i32)
    .bind(mailhost::security_for(c.host.smtp_port).as_str())
    .bind(actor.user_id)
    .execute(&st.db)
    .await
    .map_err(name_taken)?;
    audit::record(&st.db, Some(org), By::User(&actor), "mail_host.connect", &format!("{} ({})", c.name, c.host.url))
        .await;
    let mut v = one(&st, id).await?;
    v["domains"] = json!(c.domains);
    Ok(Json(v))
}

async fn load(st: &AppState, id: Uuid) -> ApiResult<(Uuid, Host)> {
    Host::load(st, id).await?.ok_or_else(|| AppError::NotFound("mail host".into()))
}

/// `PATCH /api/mail-hosts/{id}`: change a host; what is left out stays. Mail servers made
/// on it before keep their SMTP settings.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<HostBody>,
) -> ApiResult<Json<Value>> {
    let (org, old) = load(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let old_name: String =
        sqlx::query_scalar("SELECT name FROM mail_hosts WHERE id = $1").bind(id).fetch_one(&st.db).await?;
    let c = check(b, Some((old_name, old))).await?;
    sqlx::query(
        "UPDATE mail_hosts SET name = $2, kind = $3, url = $4, api_key_enc = $5, smtp_host = $6, smtp_port = $7, smtp_security = $8
         WHERE id = $1",
    )
    .bind(id)
    .bind(&c.name)
    .bind(c.host.kind.as_str())
    .bind(&c.host.url)
    .bind(st.crypto.seal(c.host.key().as_bytes()))
    .bind(&c.host.smtp_host)
    .bind(c.host.smtp_port as i32)
    .bind(mailhost::security_for(c.host.smtp_port).as_str())
    .execute(&st.db)
    .await
    .map_err(name_taken)?;
    audit::record(&st.db, Some(org), By::User(&actor), "mail_host.update", &c.name).await;
    let mut v = one(&st, id).await?;
    v["domains"] = json!(c.domains);
    Ok(Json(v))
}

/// `DELETE /api/mail-hosts/{id}`: forget a host. Its mailboxes stay on the server, and
/// their mail servers keep sending.
pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, name): (Uuid, String) = sqlx::query_as("SELECT org_id, name FROM mail_hosts WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("mail host".into()))?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    sqlx::query("DELETE FROM mail_hosts WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "mail_host.disconnect", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/mail-hosts/{id}/domains`
pub async fn domains(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, host) = load(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    Ok(Json(json!(host.domains().await.map_err(bad)?)))
}

#[derive(Deserialize)]
pub struct MailboxBody {
    local_part: String,
    domain: String,
    /// The name mail is sent under.
    display_name: Option<String>,
    /// In MiB; 0 is no limit on Mailcow (if the key may set it) and the domain's default on Mailu.
    quota_mb: Option<u32>,
    /// The mail server's name in Genesis X; the part before the @ when left out.
    name: Option<String>,
    allowed_recipients: Option<Vec<String>>,
}

/// Default mailbox size, in MiB.
const QUOTA_MB: u32 = 1024;

/// `POST /api/mail-hosts/{id}/mailboxes`: create a mailbox with a random password and add
/// it as a mail server.
pub async fn create_mailbox(
    State(st): State<AppState>,
    actor: Actor,
    Path(host_id): Path<Uuid>,
    Json(b): Json<MailboxBody>,
) -> ApiResult<Json<Value>> {
    let (org, host) = load(&st, host_id).await?;
    org_access(&st.db, &actor, org).await?.require(Perm::EmailManage)?;
    let local = mailhost::local_part(&b.local_part).map_err(bad)?;
    let domain = b.domain.trim().trim_start_matches('@').to_lowercase();
    if domain.is_empty() {
        return Err(bad("pick a domain"));
    }
    let address = format!("{local}@{domain}");
    mail::address(&address).map_err(bad)?;
    let display = b.display_name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    let quota = b.quota_mb.unwrap_or(QUOTA_MB);
    if quota > 10 << 20 {
        return Err(bad("the quota is in MiB; at most 10485760"));
    }
    let name = b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&local).to_string();
    let allowed = mail::normalize_allowed(b.allowed_recipients.as_deref().unwrap_or_default()).map_err(bad)?;
    let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mail_servers WHERE org_id = $1 AND name = $2)")
        .bind(org)
        .bind(&name)
        .fetch_one(&st.db)
        .await?;
    if taken {
        return Err(bad("a mail server with this name already exists"));
    }

    let password = mailhost::password();
    host.add_mailbox(&local, &domain, display.as_deref().unwrap_or(""), quota, &password).await.map_err(bad)?;
    let id = Uuid::new_v4();
    let saved = sqlx::query(
        "INSERT INTO mail_servers (id, org_id, name, host, port, security, username, password_enc, from_address, from_name,
                                   allowed_recipients, created_by, mail_host_id, mailbox, imap_host, imap_port, imap_security)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $7, $9, $10, $11, $12, $7, $4, 993, 'tls')",
    )
    .bind(id)
    .bind(org)
    .bind(&name)
    .bind(&host.smtp_host)
    .bind(host.smtp_port as i32)
    .bind(mailhost::security_for(host.smtp_port).as_str())
    .bind(&address)
    .bind(st.crypto.seal(password.as_bytes()))
    .bind(&display)
    .bind(&allowed)
    .bind(actor.user_id)
    .bind(host_id)
    .execute(&st.db)
    .await;
    if let Err(e) = saved {
        // Do not leave a mailbox nobody has the password of.
        if let Err(undo) = host.delete_mailbox(&address).await {
            tracing::warn!(%address, "could not remove the mailbox after a failed save: {undo}");
        }
        return Err(match e {
            sqlx::Error::Database(d) if d.is_unique_violation() => bad("a mail server with this name already exists"),
            e => e.into(),
        });
    }
    audit::record(&st.db, Some(org), By::User(&actor), "mail_host.mailbox.create", &address).await;
    Ok(Json(json!({ "id": id, "name": name, "address": address })))
}

/// Delete a mail server's mailbox on its host, for `DELETE /api/mail-servers/{id}?mailbox=true`.
pub async fn delete_mailbox(st: &AppState, host: Option<Uuid>, address: &str) -> ApiResult<()> {
    let gone = || bad("its mail host is no longer connected; delete the mailbox on the mail server itself");
    let (_, h) = Host::load(st, host.ok_or_else(gone)?).await?.ok_or_else(gone)?;
    h.delete_mailbox(address).await.map_err(bad)
}
