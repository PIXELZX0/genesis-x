use crate::{
    auth::{Actor, SESSION_COOKIE, SESSION_DAYS},
    crypto::{hash_password, sha256_hex, token, verify_password},
    error::{bad, ApiResult, AppError},
    state::AppState,
};
use axum::{
    extract::State,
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

pub async fn register(State(st): State<AppState>, Json(r): Json<Register>) -> ApiResult<impl IntoResponse> {
    let email = r.email.trim().to_lowercase();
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
    if users > 0 && !st.cfg.allow_signup {
        return Err(AppError::Forbidden("sign-up is disabled; ask an admin to add you".into()));
    }
    let id = Uuid::new_v4();
    let org = Uuid::new_v4();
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
            AppError::Conflict(_) => AppError::Conflict("an account with this email already exists".into()),
            o => o,
        })?;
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
    tx.commit().await?;
    let headers = new_session(&st, id).await?;
    Ok((headers, Json(json!({ "id": id, "superadmin": users == 0 }))))
}

pub async fn login(State(st): State<AppState>, Json(r): Json<Login>) -> ApiResult<impl IntoResponse> {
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
    let id = row.expect("checked").0;
    Ok((new_session(&st, id).await?, Json(json!({ "id": id }))))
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
    let orgs: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT o.id, o.name, m.role FROM org_members m JOIN organizations o ON o.id = m.org_id WHERE m.user_id = $1 ORDER BY o.created_at",
    )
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
        .filter(|(id, _, _)| actor.key.as_ref().is_none_or(|k| k.org_id == *id))
        .map(|(id, name, role)| {
            let t: Vec<Value> =
                teams.iter().filter(|t| t.1 == id).map(|t| json!({ "id": t.0, "name": t.2, "role": t.3 })).collect();
            json!({ "id": id, "name": name, "role": role, "teams": t })
        })
        .collect();
    Ok(Json(json!({
        "id": actor.user_id, "name": actor.name, "email": actor.email,
        "is_superadmin": actor.is_superadmin, "orgs": orgs, "via_api_key": actor.key.is_some(),
        "default_image": st.cfg.default_image,
        "desktop_image": st.cfg.desktop_image,
    })))
}
