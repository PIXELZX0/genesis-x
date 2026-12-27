//! Opening the vault, and signing the iOS app in with a passkey.
//!
//! The vault's pages and API answer only after the person confirms it is them again,
//! with their password or one of their passkeys; the vault then stays open for that
//! sign-in while it is used (`vault::UNLOCK_MINUTES`).
//!
//! The iOS app uses passkeys itself when it was built for the server's domain (Apple
//! needs the domain in the app and `/.well-known/apple-app-site-association` here, see
//! `GX_IOS_APP_IDS`). For any other server it opens `/app-auth` in a browser sheet:
//! the page checks the password or passkey, and hands the app a one-time code that only
//! the app can exchange, since it alone knows the verifier behind the code's challenge.
use crate::{
    api::{
        auth::{new_session, password_user},
        passkeys::{self, Assertion, Client},
    },
    auth::Actor,
    crypto::{sha256_hex, token, verify_password},
    error::{bad, ApiResult, AppError},
    state::AppState,
    vault,
};
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// How long a code from `/app-auth` waits for the app.
const CODE_MINUTES: i32 = 2;

/// `GET /api/vault/lock`: whether the vault is open for this sign-in, and how it opens.
pub async fn status(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    let until: Option<(chrono::DateTime<chrono::Utc>,)> = sqlx::query_as(
        "SELECT expires_at FROM vault_unlocks WHERE credential = $1 AND user_id = $2 AND expires_at > now()",
    )
    .bind(&actor.credential)
    .bind(actor.user_id)
    .fetch_optional(&st.db)
    .await?;
    let (passkeys,): (i64,) = sqlx::query_as("SELECT count(*) FROM passkeys WHERE user_id = $1")
        .bind(actor.user_id)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(json!({
        "unlocked": until.is_some(),
        "expires_at": until.map(|u| u.0),
        "minutes": vault::UNLOCK_MINUTES,
        "passkeys": passkeys > 0,
    })))
}

fn opened(until: chrono::DateTime<chrono::Utc>) -> Json<Value> {
    Json(json!({ "unlocked": true, "expires_at": until, "minutes": vault::UNLOCK_MINUTES }))
}

#[derive(Deserialize)]
pub struct PasswordBody {
    password: String,
}

/// `POST /api/vault/unlock`: opens the vault with the person's password.
pub async fn with_password(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<PasswordBody>,
) -> ApiResult<Json<Value>> {
    let (hash,): (String,) =
        sqlx::query_as("SELECT password_hash FROM users WHERE id = $1").bind(actor.user_id).fetch_one(&st.db).await?;
    if !verify_password(&b.password, &hash) {
        crate::audit::record(&st.db, None, crate::audit::By::User(&actor), "vault.unlock_failed", "password").await;
        return Err(AppError::Forbidden("wrong password".into()));
    }
    Ok(opened(vault::unlock(&st, &actor, "password").await?))
}

/// `POST /api/vault/unlock/passkey/begin`: options to sign with one of the person's own
/// passkeys (`?client=ios` from the app).
pub async fn passkey_begin(
    State(st): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Query(client): Query<Client>,
) -> ApiResult<Json<Value>> {
    passkeys::assertion_options(&st, &headers, &client, "vault", Some(actor.user_id)).await
}

#[derive(Deserialize)]
pub struct PasskeyBody {
    credential: Assertion,
}

/// `POST /api/vault/unlock/passkey/finish`: opens the vault with the signed challenge.
pub async fn passkey_finish(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<PasskeyBody>,
) -> ApiResult<Json<Value>> {
    let user = passkeys::check_assertion(&st, "vault", &b.credential).await?;
    if user != actor.user_id {
        return Err(AppError::Forbidden("this passkey belongs to another account".into()));
    }
    Ok(opened(vault::unlock(&st, &actor, "passkey").await?))
}

/// `POST /api/vault/lock`: closes the vault for this sign-in now.
pub async fn lock(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    sqlx::query("DELETE FROM vault_unlocks WHERE credential = $1").bind(&actor.credential).execute(&st.db).await?;
    Ok(Json(json!({ "unlocked": false })))
}

// ---- The app's sign-in page ----

#[derive(Deserialize)]
pub struct AppCodeBody {
    /// `signin` or `unlock`.
    purpose: String,
    /// base64url SHA-256 of the app's verifier.
    challenge: String,
    email: Option<String>,
    password: Option<String>,
    /// A passkey signature over a challenge from `/api/auth/passkey/login/begin`.
    credential: Option<Assertion>,
}

/// `POST /api/auth/app-code`: the `/app-auth` page checks a password or passkey and gets
/// a one-time code to hand to the app. Nobody is signed in to the browser.
pub async fn app_code(State(st): State<AppState>, Json(b): Json<AppCodeBody>) -> ApiResult<Json<Value>> {
    if b.purpose != "signin" && b.purpose != "unlock" {
        return Err(bad("purpose must be signin or unlock"));
    }
    check_challenge(&b.challenge)?;
    let user = match (&b.credential, &b.email, &b.password) {
        (Some(c), _, _) => passkeys::check_assertion(&st, "login", c).await?,
        (None, Some(e), Some(p)) => password_user(&st, e, p).await?,
        _ => return Err(bad("send an email and password, or a passkey")),
    };
    Ok(Json(json!({ "code": put_code(&st, user, &b.purpose, &b.challenge).await? })))
}

fn check_challenge(challenge: &str) -> ApiResult<()> {
    let challenge = challenge.trim();
    if challenge.len() != 43 || base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(challenge).is_err() {
        return Err(bad("challenge must be a base64url SHA-256 hash"));
    }
    Ok(())
}

/// A one-time code for `purpose` that only the holder of the challenge's verifier can use.
pub(crate) async fn put_code(st: &AppState, user: Uuid, purpose: &str, challenge: &str) -> ApiResult<String> {
    check_challenge(challenge)?;
    sqlx::query("DELETE FROM app_auth_codes WHERE expires_at < now()").execute(&st.db).await?;
    let code = token("gxc_");
    sqlx::query(
        "INSERT INTO app_auth_codes (code_hash, user_id, purpose, challenge, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(mins => $5))",
    )
    .bind(sha256_hex(&code))
    .bind(user)
    .bind(purpose)
    .bind(challenge.trim())
    .bind(CODE_MINUTES)
    .execute(&st.db)
    .await?;
    Ok(code)
}

#[derive(Deserialize)]
pub struct ExchangeBody {
    code: String,
    verifier: String,
}

/// Uses up a code for `purpose` whose challenge the verifier answers; returns its user.
pub(crate) async fn take_code(st: &AppState, purpose: &str, b: &ExchangeBody) -> ApiResult<Uuid> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "DELETE FROM app_auth_codes WHERE code_hash = $1 AND purpose = $2 AND expires_at > now() RETURNING user_id, challenge",
    )
    .bind(sha256_hex(b.code.trim()))
    .bind(purpose)
    .fetch_optional(&st.db)
    .await?;
    let (user, challenge) = row.ok_or_else(|| bad("this sign-in expired or was already used; try again"))?;
    let answer = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(b.verifier.as_bytes()));
    if answer != challenge {
        return Err(AppError::Forbidden("this sign-in was started by another app".into()));
    }
    Ok(user)
}

/// `POST /api/auth/app-code/session`: the app trades a sign-in code for a session.
pub async fn app_session(State(st): State<AppState>, Json(b): Json<ExchangeBody>) -> ApiResult<impl IntoResponse> {
    let user = take_code(&st, "signin", &b).await?;
    Ok((new_session(&st, user).await?, Json(json!({ "id": user }))))
}

/// `POST /api/vault/unlock/code`: the app opens the vault with a code from `/app-auth`.
pub async fn with_code(
    State(st): State<AppState>,
    actor: Actor,
    Json(b): Json<ExchangeBody>,
) -> ApiResult<Json<Value>> {
    let user = take_code(&st, "unlock", &b).await?;
    if user != actor.user_id {
        return Err(AppError::Forbidden("you confirmed another account than the one signed in here".into()));
    }
    Ok(opened(vault::unlock(&st, &actor, "passkey or password (app)").await?))
}

/// `GET /.well-known/apple-app-site-association`: lets the iOS apps in
/// `GX_IOS_APP_IDS` (`TEAMID.bundle.id`) use passkeys for this domain.
pub async fn apple_app_site_association(State(st): State<AppState>) -> Response {
    if st.cfg.ios_app_ids.is_empty() {
        return (StatusCode::NOT_FOUND, "no iOS apps are set up (GX_IOS_APP_IDS)").into_response();
    }
    ([(header::CONTENT_TYPE, "application/json")], Json(json!({ "webcredentials": { "apps": st.cfg.ios_app_ids } })))
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_answers_match_rfc7636() {
        // RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let answer = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(answer, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }
}
