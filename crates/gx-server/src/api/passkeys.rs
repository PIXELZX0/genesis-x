//! Passkeys: signing in with a WebAuthn credential instead of a password, and the
//! signed-in user's list of them. The checks themselves live in `crate::webauthn`.
use crate::{
    api::auth::new_session,
    auth::{own_origin, Actor},
    error::{bad, ApiResult, AppError},
    state::AppState,
    webauthn::{self, b64url, from_b64url, ClientData, Expect},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

/// How long the browser has to finish a ceremony; also the browser-side timeout.
const CHALLENGE_MINUTES: i32 = 10;

/// Who runs the ceremony: the panel in a browser (the default), or the iOS app with
/// the platform's passkeys (`?client=ios`), which writes `https://<rp id>` as the origin
/// in what it signs whatever port the server listens on.
#[derive(Deserialize, Default)]
pub struct Client {
    #[serde(default)]
    client: Option<String>,
}

impl Client {
    fn native(&self) -> bool {
        self.client.as_deref() == Some("ios")
    }
}

/// The panel origin the request came from, and the relying party ID passkeys made
/// there are scoped to: its host name, without the port. The app sends its server's
/// origin the same way.
pub(crate) fn relying_party(st: &AppState, headers: &HeaderMap, client: &Client) -> ApiResult<(String, String)> {
    let origin =
        own_origin(st, headers)?.ok_or_else(|| bad("passkeys work only from the panel in a browser or the app"))?;
    let host = origin.split_once("://").map_or(origin, |(_, h)| h);
    let rp_id = without_port(host).to_ascii_lowercase();
    if client.native() {
        return Ok((format!("https://{rp_id}"), rp_id));
    }
    Ok((origin.to_string(), rp_id))
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((h, port)) if !host.ends_with(']') && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    }
}

pub(crate) async fn new_challenge(
    st: &AppState,
    purpose: &str,
    user: Option<Uuid>,
    origin: &str,
    rp_id: &str,
) -> ApiResult<Vec<u8>> {
    sqlx::query("DELETE FROM webauthn_challenges WHERE expires_at < now()").execute(&st.db).await?;
    let mut c = vec![0u8; 32];
    rand::thread_rng().fill_bytes(&mut c);
    sqlx::query(
        "INSERT INTO webauthn_challenges (challenge, purpose, user_id, origin, rp_id, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(mins => $6))",
    )
    .bind(&c)
    .bind(purpose)
    .bind(user)
    .bind(origin)
    .bind(rp_id)
    .bind(CHALLENGE_MINUTES)
    .execute(&st.db)
    .await?;
    Ok(c)
}

/// Uses up the challenge the browser signed; returns who asked for it and where.
pub(crate) async fn take_challenge(
    st: &AppState,
    purpose: &str,
    challenge: &[u8],
) -> ApiResult<(Option<Uuid>, String, String)> {
    sqlx::query_as(
        "DELETE FROM webauthn_challenges WHERE challenge = $1 AND purpose = $2 AND expires_at > now()
         RETURNING user_id, origin, rp_id",
    )
    .bind(challenge)
    .bind(purpose)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| bad("this passkey request expired; try again"))
}

fn not_verified(e: webauthn::Error) -> AppError {
    AppError::Forbidden(format!("the passkey could not be verified: {e}"))
}

fn panel_only(actor: &Actor) -> ApiResult<()> {
    if actor.key.is_some() {
        return Err(AppError::Forbidden("passkeys are managed in the panel, not with API keys".into()));
    }
    Ok(())
}

fn decode(field: &str, s: &str) -> ApiResult<Vec<u8>> {
    from_b64url(s).map_err(|_| bad(format!("{field} is not base64url")))
}

pub async fn list(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    panel_only(&actor)?;
    let rows: Vec<(Uuid, String, String, bool, chrono::DateTime<chrono::Utc>, Option<chrono::DateTime<chrono::Utc>>)> =
        sqlx::query_as(
            "SELECT id, name, rp_id, backed_up, created_at, last_used_at FROM passkeys WHERE user_id = $1 ORDER BY created_at",
        )
        .bind(actor.user_id)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, rp_id, backed_up, created_at, last_used_at)| json!({
            "id": id, "name": name, "rp_id": rp_id, "backed_up": backed_up,
            "created_at": created_at, "last_used_at": last_used_at,
        }))
        .collect::<Vec<_>>())))
}

/// Options for `navigator.credentials.create()`, base64url where WebAuthn wants bytes.
pub async fn register_begin(
    State(st): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Query(client): Query<Client>,
) -> ApiResult<Json<Value>> {
    panel_only(&actor)?;
    let (origin, rp_id) = relying_party(&st, &headers, &client)?;
    let existing: Vec<(Vec<u8>, Vec<String>)> =
        sqlx::query_as("SELECT credential_id, transports FROM passkeys WHERE user_id = $1 AND rp_id = $2")
            .bind(actor.user_id)
            .bind(&rp_id)
            .fetch_all(&st.db)
            .await?;
    let challenge = new_challenge(&st, "register", Some(actor.user_id), &origin, &rp_id).await?;
    Ok(Json(json!({ "publicKey": {
        "challenge": b64url(&challenge),
        "rp": { "id": rp_id, "name": "Genesis X" },
        "user": { "id": b64url(actor.user_id.as_bytes()), "name": actor.email, "displayName": actor.name },
        "pubKeyCredParams": webauthn::ALGORITHMS.iter().map(|a| json!({ "type": "public-key", "alg": a })).collect::<Vec<_>>(),
        "timeout": CHALLENGE_MINUTES * 60_000,
        "attestation": "none",
        "authenticatorSelection": { "residentKey": "required", "requireResidentKey": true, "userVerification": "required" },
        // Stops the browser from registering the same authenticator twice.
        "excludeCredentials": existing.iter().map(|(id, tr)| json!({ "type": "public-key", "id": b64url(id), "transports": tr })).collect::<Vec<_>>(),
    }})))
}

#[derive(Deserialize)]
pub struct RegisterFinish {
    name: Option<String>,
    credential: NewCredential,
}

#[derive(Deserialize)]
pub struct NewCredential {
    #[serde(rename = "rawId")]
    raw_id: String,
    response: AttestationResponse,
}

#[derive(Deserialize)]
pub struct AttestationResponse {
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    #[serde(rename = "attestationObject")]
    attestation_object: String,
    #[serde(default)]
    transports: Vec<String>,
}

pub async fn register_finish(
    State(st): State<AppState>,
    actor: Actor,
    Json(r): Json<RegisterFinish>,
) -> ApiResult<impl IntoResponse> {
    panel_only(&actor)?;
    let resp = &r.credential.response;
    let cd_json = decode("clientDataJSON", &resp.client_data_json)?;
    let cd = ClientData::parse(&cd_json).map_err(not_verified)?;
    let (user, origin, rp_id) = take_challenge(&st, "register", &cd.challenge).await?;
    if user != Some(actor.user_id) {
        return Err(AppError::Forbidden("this passkey request belongs to another user".into()));
    }
    let cred = webauthn::verify_registration(
        &Expect { origin: &origin, rp_id: &rp_id },
        &cd,
        &decode("attestationObject", &resp.attestation_object)?,
        &decode("rawId", &r.credential.raw_id)?,
    )
    .map_err(not_verified)?;
    let name = r.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Passkey");
    let name: String = name.chars().take(80).collect();
    let transports: Vec<String> = resp.transports.iter().take(8).map(|t| t.chars().take(32).collect()).collect();
    let aaguid = Some(Uuid::from_bytes(cred.aaguid)).filter(|u| !u.is_nil());
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO passkeys (id, user_id, credential_id, public_key, algorithm, sign_count, rp_id, name, transports, aaguid, backed_up)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(id)
    .bind(actor.user_id)
    .bind(&cred.id)
    .bind(&cred.public_key)
    .bind(cred.algorithm as i32)
    .bind(cred.sign_count as i64)
    .bind(&rp_id)
    .bind(&name)
    .bind(&transports)
    .bind(aaguid)
    .bind(cred.backed_up)
    .execute(&st.db)
    .await
    .map_err(|e| match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("this passkey is already registered".into()),
        o => o,
    })?;
    Ok(Json(json!({ "id": id, "name": name, "rp_id": rp_id, "backed_up": cred.backed_up })))
}

#[derive(Deserialize)]
pub struct Rename {
    name: String,
}

pub async fn rename(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(r): Json<Rename>,
) -> ApiResult<Json<Value>> {
    panel_only(&actor)?;
    let name = r.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(bad("passkey names need 1 to 80 characters"));
    }
    let done = sqlx::query("UPDATE passkeys SET name = $1 WHERE id = $2 AND user_id = $3")
        .bind(name)
        .bind(id)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound("passkey".into()));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    panel_only(&actor)?;
    let done = sqlx::query("DELETE FROM passkeys WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound("passkey".into()));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Options for `navigator.credentials.get()`. No account is named: the browser offers the
/// passkeys it holds for this site, and the one picked says whose it is.
pub async fn login_begin(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(client): Query<Client>,
) -> ApiResult<Json<Value>> {
    assertion_options(&st, &headers, &client, "login", None).await
}

/// Options for `navigator.credentials.get()` for `purpose`. With a user, only that
/// person's passkeys for this site are offered.
pub(crate) async fn assertion_options(
    st: &AppState,
    headers: &HeaderMap,
    client: &Client,
    purpose: &str,
    user: Option<Uuid>,
) -> ApiResult<Json<Value>> {
    let (origin, rp_id) = relying_party(st, headers, client)?;
    let allow: Vec<(Vec<u8>, Vec<String>)> = match user {
        Some(u) => {
            let keys: Vec<(Vec<u8>, Vec<String>)> =
                sqlx::query_as("SELECT credential_id, transports FROM passkeys WHERE user_id = $1 AND rp_id = $2")
                    .bind(u)
                    .bind(&rp_id)
                    .fetch_all(&st.db)
                    .await?;
            if keys.is_empty() {
                return Err(bad(format!(
                    "you have no passkey for {rp_id}; use your password, or add a passkey in your account"
                )));
            }
            keys
        }
        None => vec![],
    };
    let challenge = new_challenge(st, purpose, user, &origin, &rp_id).await?;
    Ok(Json(json!({ "publicKey": {
        "challenge": b64url(&challenge),
        "rpId": rp_id,
        "timeout": CHALLENGE_MINUTES * 60_000,
        "userVerification": "required",
        "allowCredentials": allow.iter().map(|(id, tr)| json!({ "type": "public-key", "id": b64url(id), "transports": tr })).collect::<Vec<_>>(),
    }})))
}

#[derive(Deserialize)]
pub struct LoginFinish {
    credential: Assertion,
}

#[derive(Deserialize)]
pub struct Assertion {
    #[serde(rename = "rawId")]
    raw_id: String,
    response: AssertionResponse,
}

#[derive(Deserialize)]
pub struct AssertionResponse {
    #[serde(rename = "clientDataJSON")]
    client_data_json: String,
    #[serde(rename = "authenticatorData")]
    authenticator_data: String,
    signature: String,
    #[serde(rename = "userHandle")]
    user_handle: Option<String>,
}

pub async fn login_finish(State(st): State<AppState>, Json(r): Json<LoginFinish>) -> ApiResult<impl IntoResponse> {
    let user_id = check_assertion(&st, "login", &r.credential).await?;
    Ok((new_session(&st, user_id).await?, Json(json!({ "id": user_id }))))
}

/// Checks a passkey signature over a challenge made for `purpose`, and returns whose
/// passkey it is. A challenge made for one person accepts only that person's passkeys.
pub(crate) async fn check_assertion(st: &AppState, purpose: &str, credential: &Assertion) -> ApiResult<Uuid> {
    let resp = &credential.response;
    let cd_json = decode("clientDataJSON", &resp.client_data_json)?;
    let cd = ClientData::parse(&cd_json).map_err(not_verified)?;
    let (for_user, origin, rp_id) = take_challenge(st, purpose, &cd.challenge).await?;
    let raw_id = decode("rawId", &credential.raw_id)?;
    let row: Option<(Uuid, Uuid, Vec<u8>, i64, String)> =
        sqlx::query_as("SELECT id, user_id, public_key, sign_count, rp_id FROM passkeys WHERE credential_id = $1")
            .bind(&raw_id)
            .fetch_optional(&st.db)
            .await?;
    let (id, user_id, public_key, count, key_rp) = row.ok_or_else(|| {
        AppError::Forbidden(
            "this passkey is not registered here; it may have been removed. Sign in with your password and add it again".into(),
        )
    })?;
    if key_rp != rp_id {
        return Err(AppError::Forbidden(format!("this passkey was made for {key_rp}; open the panel there to use it")));
    }
    if let Some(h) = resp.user_handle.as_deref().filter(|h| !h.is_empty()) {
        if decode("userHandle", h)? != user_id.as_bytes() {
            return Err(AppError::Forbidden("the passkey does not belong to its account".into()));
        }
    }
    let a = webauthn::verify_assertion(
        &Expect { origin: &origin, rp_id: &rp_id },
        &cd,
        &cd_json,
        &decode("authenticatorData", &resp.authenticator_data)?,
        &decode("signature", &resp.signature)?,
        &public_key,
        u32::try_from(count).unwrap_or(u32::MAX),
    )
    .map_err(not_verified)?;
    sqlx::query("UPDATE passkeys SET sign_count = $1, backed_up = $2, last_used_at = now() WHERE id = $3")
        .bind(a.sign_count as i64)
        .bind(a.backed_up)
        .bind(id)
        .execute(&st.db)
        .await?;
    if for_user.is_some_and(|u| u != user_id) {
        return Err(AppError::Forbidden("this passkey belongs to another account".into()));
    }
    Ok(user_id)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rp_id_drops_the_port() {
        use super::without_port;
        assert_eq!(without_port("localhost:8080"), "localhost");
        assert_eq!(without_port("gx.example.com"), "gx.example.com");
        assert_eq!(without_port("[::1]"), "[::1]");
        assert_eq!(without_port("[::1]:8080"), "[::1]");
    }
}
