use crate::{
    audit::{self, By},
    auth::Actor,
    crypto::{sha256_hex, token},
    error::{bad, forbidden, ApiResult},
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

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let rows: Vec<(Uuid, String, String, Vec<String>, String, chrono::DateTime<chrono::Utc>, Option<chrono::DateTime<chrono::Utc>>, Option<chrono::DateTime<chrono::Utc>>)> = sqlx::query_as(
        "SELECT k.id, k.name, k.prefix, k.scopes, u.name, k.created_at, k.last_used_at, k.expires_at
         FROM api_keys k JOIN users u ON u.id = k.user_id WHERE k.org_id = $1 AND ($2 OR k.user_id = $3) ORDER BY k.created_at DESC",
    )
    .bind(org)
    .bind(acc.can(Perm::KeysManage))
    .bind(actor.user_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, prefix, scopes, owner, c, used, exp)| json!({ "id": id, "name": name, "prefix": prefix, "scopes": scopes, "owner": owner, "created_at": c, "last_used_at": used, "expires_at": exp }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct Body {
    name: String,
    #[serde(default)]
    scopes: Vec<String>,
    expires_in_days: Option<i32>,
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    if actor.key.is_some() {
        return Err(forbidden());
    }
    org_access(&st.db, &actor, org).await?.require(Perm::KeysCreate)?;
    let name = b.name.trim();
    if name.is_empty() {
        return Err(bad("name is required"));
    }
    let scopes = if b.scopes.is_empty() { vec!["*".to_string()] } else { b.scopes };
    if scopes.iter().any(|s| !["*", "read", "run"].contains(&s.as_str())) {
        return Err(bad("scopes are *, read or run"));
    }
    let key = token("gx_live_");
    let prefix: String = key.chars().take(12).collect();
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO api_keys (id, user_id, org_id, name, prefix, key_hash, scopes, expires_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7, CASE WHEN $8::int IS NULL THEN NULL ELSE now() + make_interval(days => $8) END)",
    )
    .bind(id)
    .bind(actor.user_id)
    .bind(org)
    .bind(name)
    .bind(&prefix)
    .bind(sha256_hex(&key))
    .bind(&scopes)
    .bind(b.expires_in_days)
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(org), By::User(&actor), "key.create", &format!("{name} · {}", scopes.join(","))).await;
    Ok(Json(json!({ "id": id, "key": key, "prefix": prefix, "note": "Store this key now; it is shown only once." })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as("SELECT org_id, user_id, name FROM api_keys WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?;
    let (org, owner, name) = row.ok_or_else(|| crate::error::AppError::NotFound("API key".into()))?;
    let acc = org_access(&st.db, &actor, org).await?;
    if owner != actor.user_id && !acc.can(Perm::KeysManage) {
        return Err(forbidden());
    }
    sqlx::query("DELETE FROM api_keys WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "key.revoke", &name).await;
    Ok(Json(json!({ "ok": true })))
}
