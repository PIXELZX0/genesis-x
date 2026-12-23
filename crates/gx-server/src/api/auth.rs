use super::roles::{self, INVITE_ROLES, MEMBER_ROLES};
use crate::{
    audit::{self, By},
    auth::{Actor, SESSION_COOKIE, SESSION_DAYS},
    crypto::{hash_password, sha256_hex, token, verify_password},
    error::{bad, ApiResult, AppError},
    mail::{self, Outgoing},
    state::AppState,
};
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, HeaderValue},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Register {
    email: String,
    name: String,
    password: String,
    /// Token from an invitation email: joins the inviting organizations, even when
    /// sign-up is closed.
    #[serde(default)]
    invite: Option<String>,
}

#[derive(Deserialize)]
pub struct Login {
    email: String,
    password: String,
}

fn session_cookie(st: &AppState, tok: &str, max_age: i64) -> HeaderValue {
    let secure = if st.cfg.secure_cookies { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{SESSION_COOKIE}={tok}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}"))
        .expect("cookie")
}

pub(crate) async fn new_session(st: &AppState, user: Uuid) -> ApiResult<HeaderMap> {
    let tok = token("gxs_");
    sqlx::query("INSERT INTO user_sessions (token_hash, user_id, expires_at) VALUES ($1, $2, now() + make_interval(days => $3))")
        .bind(sha256_hex(&tok))
        .bind(user)
        .bind(SESSION_DAYS as i32)
        .execute(&st.db)
        .await?;
    let mut h = HeaderMap::new();
    h.insert(header::SET_COOKIE, session_cookie(st, &tok, SESSION_DAYS * 86400));
    Ok(h)
}

#[derive(Deserialize)]
pub struct DeviceSession {
    /// Which device it is for, for the audit log ("Apple Watch").
    device: Option<String>,
}

/// A sign-in of its own for another device of the signed-in person (the iPhone app
/// gives one to its Apple Watch), so signing out on one does not sign out the other.
/// Only a sign-in can make one: an API key cannot turn itself into a full session.
pub async fn device_session(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<DeviceSession>,
) -> ApiResult<Json<serde_json::Value>> {
    if actor.key.is_some() {
        return Err(AppError::Forbidden("sign in with a password or passkey to add a device".into()));
    }
    let tok = token("gxs_");
    sqlx::query("INSERT INTO user_sessions (token_hash, user_id, expires_at) VALUES ($1, $2, now() + make_interval(days => $3))")
        .bind(sha256_hex(&tok))
        .bind(actor.user_id)
        .bind(SESSION_DAYS as i32)
        .execute(&st.db)
        .await?;
    let device: String = b.device.as_deref().unwrap_or("device").trim().chars().take(60).collect();
    audit::record(&st.db, None, By::User(&actor), "auth.device_session", &device).await;
    Ok(Json(json!({ "token": tok, "expires_in_days": SESSION_DAYS })))
}

fn invite_gone() -> AppError {
    bad("this invitation has expired or was withdrawn; ask for a new one")
}

/// The address a pending invitation was sent to.
async fn invite_email(st: &AppState, tok: &str) -> ApiResult<String> {
    sqlx::query_scalar("SELECT email FROM org_invites WHERE token_hash = $1 AND expires_at > now()")
        .bind(sha256_hex(tok.trim()))
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(invite_gone)
}

/// Use up an invitation: `user` joins the organization its link is from, and no other.
/// Addresses are not verified, and anyone can invite any address to an organization of
/// their own, so having one link says nothing about what else was sent to its address.
/// Gives the organization, and the role's name unless they were a member already.
async fn use_invite(
    tx: &mut sqlx::PgConnection,
    tok: &str,
    user: Uuid,
    email: &str,
) -> ApiResult<(Uuid, Option<String>)> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        org_id: Uuid,
        #[sqlx(flatten)]
        role: roles::Cols,
    }
    let i: Row = sqlx::query_as(&format!(
        "SELECT i.id, i.org_id, i.role, i.plain, {INVITE_ROLES} FROM org_invites i
         WHERE i.token_hash = $1 AND i.email = $2 AND i.expires_at > now() FOR UPDATE OF i"
    ))
    .bind(sha256_hex(tok.trim()))
    .bind(email)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(invite_gone)?;
    sqlx::query("DELETE FROM org_invites WHERE id = $1").bind(i.id).execute(&mut *tx).await?;
    let (org, given) = (i.org_id, i.role.given());
    let new =
        sqlx::query("INSERT INTO org_members (org_id, user_id, role) VALUES ($1, $2, 'member') ON CONFLICT DO NOTHING")
            .bind(org)
            .bind(user)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
    if new {
        given.store(tx, org, user).await?;
    }
    let joined = new.then(|| given.label());
    Ok((org, joined))
}

#[derive(Deserialize)]
pub struct AcceptInvite {
    token: String,
}

/// `POST /api/auth/invite/accept`: join with an invitation link, for someone who has an
/// account already. It must be the account the invitation was sent to.
pub async fn accept_invite(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<AcceptInvite>,
) -> ApiResult<Json<Value>> {
    if actor.key.is_some() {
        return Err(AppError::Forbidden("sign in to accept an invitation".into()));
    }
    let email: String =
        sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(actor.user_id).fetch_one(&st.db).await?;
    if invite_email(&st, &b.token).await? != email {
        return Err(AppError::Forbidden("this invitation was sent to another address; sign in with that one".into()));
    }
    let mut tx = st.db.begin().await?;
    let (org, joined) = use_invite(&mut tx, &b.token, actor.user_id, &email).await?;
    tx.commit().await?;
    if let Some(role) = joined {
        audit::record(&st.db, Some(org), By::User(&actor), "member.join", &format!("{email} → {role}")).await;
    }
    Ok(Json(json!({ "org": org })))
}

pub async fn register(State(st): State<AppState>, Json(r): Json<Register>) -> ApiResult<impl IntoResponse> {
    let invite = r.invite.as_deref().filter(|t| !t.trim().is_empty());
    let email = match invite {
        // The invitation was sent to this address, so it is the account's email.
        Some(t) => invite_email(&st, t).await?,
        None => r.email.trim().to_lowercase(),
    };
    let name = r.name.trim().to_string();
    if !email.contains('@') || email.len() > 200 {
        return Err(bad("enter a valid email address"));
    }
    if name.is_empty() || name.len() > 80 {
        return Err(bad("enter your name"));
    }
    if r.password.len() < 8 {
        return Err(bad("passwords need at least 8 characters"));
    }
    let (users,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users").fetch_one(&st.db).await?;
    if users > 0 && invite.is_none() && !signup_open(&st).await? {
        return Err(AppError::Forbidden(
            "sign-up on this server is by invitation only; ask an organization admin for an invitation link".into(),
        ));
    }
    let id = Uuid::new_v4();
    let hash = hash_password(&r.password)?;
    let mut tx = st.db.begin().await?;
    sqlx::query("INSERT INTO users (id, email, name, password_hash, is_superadmin) VALUES ($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(&email)
        .bind(&name)
        .bind(hash)
        .bind(users == 0)
        .execute(&mut *tx)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) if invite.is_some() => AppError::Conflict(
                "an account with this email already exists; open the invitation link in a browser and sign in to join"
                    .into(),
            ),
            AppError::Conflict(_) => AppError::Conflict("an account with this email already exists".into()),
            o => o,
        })?;
    let joined = if let Some(t) = invite {
        Some(use_invite(&mut tx, t, id, &email).await?)
    } else {
        let org = Uuid::new_v4();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(org)
            .bind(format!("{name}'s workspace"))
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO org_members (org_id, user_id, role) VALUES ($1, $2, 'owner')")
            .bind(org)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        None
    };
    tx.commit().await?;
    if let Some((org, Some(role))) = joined {
        audit::record(&st.db, Some(org), By::System(&name), "member.join", &format!("{email} → {role}")).await;
    }
    let headers = new_session(&st, id).await?;
    Ok((headers, Json(json!({ "id": id, "superadmin": users == 0 }))))
}

/// Whether anyone may create an account: the system administrators' choice, else
/// `GX_ALLOW_SIGNUP`. Invitation links and the first account work either way.
pub async fn signup_open(st: &AppState) -> ApiResult<bool> {
    let set: Option<Option<bool>> =
        sqlx::query_scalar("SELECT allow_signup FROM system_settings WHERE id").fetch_optional(&st.db).await?;
    Ok(set.flatten().unwrap_or(st.cfg.allow_signup))
}

/// `GET /api/system/signup` (system administrators): who may create an account.
pub async fn get_signup(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    if !actor.is_superadmin || actor.key.is_some() {
        return Err(AppError::Forbidden("only system administrators see sign-up settings".into()));
    }
    let row: Option<(Option<bool>, Option<chrono::DateTime<chrono::Utc>>, Option<String>)> = sqlx::query_as(
        "SELECT s.allow_signup, s.signup_updated_at, u.name FROM system_settings s
         LEFT JOIN users u ON u.id = s.signup_updated_by WHERE s.id",
    )
    .fetch_optional(&st.db)
    .await?;
    let (invites, orgs): (i64, i64) =
        sqlx::query_as("SELECT COUNT(*), COUNT(DISTINCT org_id) FROM org_invites WHERE expires_at > now()")
            .fetch_one(&st.db)
            .await?;
    let set = row.as_ref().and_then(|r| r.0);
    Ok(Json(json!({
        "allow_signup": set.unwrap_or(st.cfg.allow_signup),
        // GX_ALLOW_SIGNUP: what applies until a system administrator chooses.
        "default": st.cfg.allow_signup,
        "set": set.is_some(),
        "updated_at": row.as_ref().and_then(|r| r.1),
        "updated_by": row.and_then(|r| r.2),
        "pending_invites": invites,
        "invite_orgs": orgs,
    })))
}

#[derive(Deserialize)]
pub struct SignupInput {
    allow_signup: bool,
}

/// `PUT /api/system/signup` (system administrators): `{ allow_signup }`.
pub async fn put_signup(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<SignupInput>,
) -> ApiResult<Json<Value>> {
    if !actor.is_superadmin || actor.key.is_some() {
        return Err(AppError::Forbidden("only system administrators change who can sign up".into()));
    }
    sqlx::query(
        "INSERT INTO system_settings (id, allow_signup, signup_updated_by, signup_updated_at) VALUES (true, $1, $2, now())
         ON CONFLICT (id) DO UPDATE SET allow_signup = $1, signup_updated_by = $2, signup_updated_at = now()",
    )
    .bind(b.allow_signup)
    .bind(actor.user_id)
    .execute(&st.db)
    .await?;
    let what = if b.allow_signup { "anyone" } else { "invited people only" };
    audit::record(&st.db, None, By::User(&actor), "system.signup", what).await;
    get_signup(State(st), actor).await
}

/// `GET /api/auth/options`: what the sign-in page can offer.
pub async fn options(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let (users,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users").fetch_one(&st.db).await?;
    Ok(Json(json!({
        "signup": users == 0 || signup_open(&st).await?,
        "password_reset": mail::system_configured(&st).await,
        // The mobile app shows it when connecting and checks it is new enough.
        "version": super::system::version(&st),
    })))
}

#[derive(Deserialize)]
pub struct TokenQuery {
    token: String,
}

/// `GET /api/auth/invite?token=`: who invited the holder of an invitation link.
pub async fn invite_info(State(st): State<AppState>, Query(q): Query<TokenQuery>) -> ApiResult<Json<Value>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        email: String,
        #[sqlx(flatten)]
        role: roles::Cols,
        org: String,
        by: Option<String>,
        account: bool,
    }
    let i: Row = sqlx::query_as(&format!(
        "SELECT i.email, i.role, i.plain, {INVITE_ROLES}, o.name AS org, u.name AS by,
                EXISTS(SELECT 1 FROM users a WHERE a.email = i.email) AS account
         FROM org_invites i JOIN organizations o ON o.id = i.org_id LEFT JOIN users u ON u.id = i.invited_by
         WHERE i.token_hash = $1 AND i.expires_at > now()"
    ))
    .bind(sha256_hex(q.token.trim()))
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(invite_gone)?;
    let g = i.role.given();
    Ok(Json(json!({
        "email": i.email, "role": g.role.as_str(), "roles": g.json(), "org": i.org, "invited_by": i.by,
        // Whether to sign in and accept it, instead of making an account.
        "has_account": i.account,
    })))
}

#[derive(Deserialize)]
pub struct Forgot {
    email: String,
}

/// How long a password reset link works.
const RESET_MINUTES: i32 = 60;

/// `POST /api/auth/password/forgot`: mails a reset link when an account uses the
/// address. The answer is the same either way, so it does not reveal accounts.
pub async fn forgot(State(st): State<AppState>, headers: HeaderMap, Json(b): Json<Forgot>) -> ApiResult<Json<Value>> {
    let Some(smtp) = mail::system(&st).await? else {
        return Err(AppError::Unavailable(
            "this server cannot send email; ask an administrator to reset your password".into(),
        ));
    };
    let email = b.email.trim().to_lowercase();
    let user: Option<(Uuid, String, bool)> = sqlx::query_as(
        "SELECT u.id, u.name, EXISTS (SELECT 1 FROM password_resets r WHERE r.user_id = u.id
                                      AND r.created_at > now() - interval '1 minute')
         FROM users u WHERE u.email = $1",
    )
    .bind(&email)
    .fetch_optional(&st.db)
    .await?;
    // At most one link a minute per account, so the form cannot flood an inbox.
    if let Some((uid, name, false)) = user {
        let tok = token("gxr_");
        sqlx::query(
            "INSERT INTO password_resets (token_hash, user_id, expires_at) VALUES ($1, $2, now() + make_interval(mins => $3))",
        )
        .bind(sha256_hex(&tok))
        .bind(uid)
        .bind(RESET_MINUTES)
        .execute(&st.db)
        .await?;
        let (subject, text) =
            mail::reset_mail(mail::lang(&headers), &name, &mail::link(&st, &format!("/login?reset={tok}")));
        // Sent in the background, so how long it takes does not reveal the account either.
        tokio::spawn(async move {
            if let Err(e) = smtp.send(&Outgoing { to: vec![email], subject, text, ..Default::default() }).await {
                tracing::warn!("password reset email failed: {e}");
            }
        });
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Reset {
    token: String,
    password: String,
}

/// `POST /api/auth/password/reset`: sets the password from a reset link, signs out
/// everywhere else and signs in here.
pub async fn reset(State(st): State<AppState>, Json(b): Json<Reset>) -> ApiResult<impl IntoResponse> {
    if b.password.len() < 8 {
        return Err(bad("passwords need at least 8 characters"));
    }
    let hash = hash_password(&b.password)?;
    let mut tx = st.db.begin().await?;
    let user: Option<(Uuid,)> =
        sqlx::query_as("DELETE FROM password_resets WHERE token_hash = $1 AND expires_at > now() RETURNING user_id")
            .bind(sha256_hex(b.token.trim()))
            .fetch_optional(&mut *tx)
            .await?;
    let (uid,) = user.ok_or_else(|| bad("this link has expired or was already used; ask for a new one"))?;
    sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1").bind(uid).bind(hash).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM password_resets WHERE user_id = $1").bind(uid).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM user_sessions WHERE user_id = $1").bind(uid).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok((new_session(&st, uid).await?, Json(json!({ "id": uid }))))
}

pub async fn login(State(st): State<AppState>, Json(r): Json<Login>) -> ApiResult<impl IntoResponse> {
    let id = password_user(&st, &r.email, &r.password).await?;
    Ok((new_session(&st, id).await?, Json(json!({ "id": id }))))
}

/// Whose account an email and password open; a wrong pair is refused the same way
/// whether or not the account exists.
pub(crate) async fn password_user(st: &AppState, email: &str, password: &str) -> ApiResult<Uuid> {
    let r = Login { email: email.to_string(), password: password.to_string() };
    let row: Option<(Uuid, String)> = sqlx::query_as("SELECT id, password_hash FROM users WHERE email = $1")
        .bind(r.email.trim().to_lowercase())
        .fetch_optional(&st.db)
        .await?;
    // Verify against a dummy hash when the user is unknown so timing does not reveal accounts.
    const DUMMY: &str =
        "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$5Wm0bG2lHqvJ0yXhW9b7oHq7p8m3Y2nC0bS7j3sH5mE";
    let ok = match &row {
        Some((_, h)) => verify_password(&r.password, h),
        None => {
            let _ = verify_password(&r.password, DUMMY);
            false
        }
    };
    if !ok {
        return Err(AppError::Forbidden("wrong email or password".into()));
    }
    Ok(row.expect("checked").0)
}

pub async fn logout(State(st): State<AppState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    if let Some(tok) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()).and_then(|c| {
        c.split(';').find_map(|kv| kv.trim().strip_prefix(&format!("{SESSION_COOKIE}=")).map(String::from))
    }) {
        sqlx::query("DELETE FROM user_sessions WHERE token_hash = $1").bind(sha256_hex(&tok)).execute(&st.db).await?;
    }
    let mut h = HeaderMap::new();
    h.insert(header::SET_COOKIE, session_cookie(&st, "", 0));
    Ok((h, Json(json!({ "ok": true }))))
}

pub async fn me(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    #[derive(sqlx::FromRow)]
    struct Org {
        id: Uuid,
        name: String,
        #[sqlx(flatten)]
        role: roles::Cols,
    }
    let orgs: Vec<Org> = sqlx::query_as(&format!(
        "SELECT o.id, o.name, m.role, m.plain, {MEMBER_ROLES} FROM org_members m
         JOIN organizations o ON o.id = m.org_id WHERE m.user_id = $1 ORDER BY o.created_at"
    ))
    .bind(actor.user_id)
    .fetch_all(&st.db)
    .await?;
    let teams: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT t.id, t.org_id, t.name, tm.role FROM team_members tm JOIN teams t ON t.id = tm.team_id WHERE tm.user_id = $1 ORDER BY t.name",
    )
    .bind(actor.user_id)
    .fetch_all(&st.db)
    .await?;
    let orgs: Vec<Value> = orgs
        .into_iter()
        .filter(|o| actor.key.as_ref().is_none_or(|k| k.org_id == o.id))
        .map(|o| {
            let t: Vec<Value> =
                teams.iter().filter(|t| t.1 == o.id).map(|t| json!({ "id": t.0, "name": t.2, "role": t.3 })).collect();
            let g = o.role.given();
            // What the panel offers follows from these; the routes check them again.
            json!({
                "id": o.id, "name": o.name, "role": g.role.as_str(), "roles": g.json(),
                "permissions": g.perms.names(), "teams": t,
            })
        })
        .collect();
    Ok(Json(json!({
        "id": actor.user_id, "name": actor.name, "email": actor.email,
        "is_superadmin": actor.is_superadmin, "orgs": orgs, "via_api_key": actor.key.is_some(),
        "default_image": st.cfg.default_image,
        "desktop_image": st.cfg.desktop_image,
        "kali_image": st.cfg.kali_image,
        "kali_desktop_image": st.cfg.kali_desktop_image,
    })))
}
