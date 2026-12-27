//! Signing in the browser extension (`extension/`). It opens `/connect-browser` in a tab
//! with the hash of a secret it made (PKCE). The signed-in person confirms there, the page
//! puts a one-time code in its own address, and the extension reads it from the tab and
//! trades it for a sign-in of its own, sent as `Authorization: Bearer gxs_…`.
use super::unlock::{put_code, take_code, ExchangeBody};
use crate::{
    audit,
    auth::Actor,
    crypto::{sha256_hex, token},
    error::{ApiResult, AppError},
    state::AppState,
};
use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};

/// How long the extension stays signed in.
const DAYS: i32 = 90;

#[derive(Deserialize)]
pub struct CodeBody {
    /// base64url SHA-256 of the extension's verifier.
    challenge: String,
}

/// `POST /api/auth/extension-code`: the signed-in person lets the extension sign in as them.
pub async fn code(State(st): State<AppState>, actor: Actor, Json(b): Json<CodeBody>) -> ApiResult<Json<Value>> {
    if actor.key.is_some() {
        return Err(AppError::Forbidden("sign in to the panel to connect a browser".into()));
    }
    Ok(Json(json!({ "code": put_code(&st, actor.user_id, "extension", &b.challenge).await? })))
}

#[derive(Deserialize)]
pub struct SessionBody {
    #[serde(flatten)]
    exchange: ExchangeBody,
    /// "Chrome on Linux", for the audit log.
    #[serde(default)]
    device: String,
}

/// `POST /api/auth/extension-code/session`: the extension trades the code for its token.
pub async fn session(State(st): State<AppState>, Json(b): Json<SessionBody>) -> ApiResult<Json<Value>> {
    let user = take_code(&st, "extension", &b.exchange).await?;
    let tok = token("gxs_");
    sqlx::query("INSERT INTO user_sessions (token_hash, user_id, expires_at) VALUES ($1, $2, now() + make_interval(days => $3))")
        .bind(sha256_hex(&tok))
        .bind(user)
        .bind(DAYS)
        .execute(&st.db)
        .await?;
    let (name, email, su): (String, String, bool) =
        sqlx::query_as("SELECT name, email, is_superadmin FROM users WHERE id = $1")
            .bind(user)
            .fetch_one(&st.db)
            .await?;
    let actor = Actor {
        user_id: user,
        name,
        email,
        is_superadmin: su,
        key: None,
        credential: format!("s:{}", sha256_hex(&tok)),
    };
    let device: String = b.device.trim().chars().take(60).collect();
    audit::record(&st.db, None, audit::By::User(&actor), "auth.extension", &device).await;
    Ok(Json(json!({ "token": tok, "expires_in_days": DAYS })))
}
