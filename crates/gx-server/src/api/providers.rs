use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use gx_llm::{ChatRequest, Message, Provider, ProviderKind};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

type Row = (Uuid, String, String, Option<String>, Option<String>, Vec<String>, chrono::DateTime<chrono::Utc>, i64);

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, p.name, p.kind, p.base_url, p.key_hint, p.models, p.created_at,
                (SELECT COUNT(*) FROM agents a WHERE a.credential_id = p.id)
         FROM provider_credentials p WHERE p.org_id = $1 ORDER BY p.created_at",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, kind, base_url, hint, models, at, agents)| json!({
            "id": id, "name": name, "kind": kind, "base_url": base_url, "key_hint": hint,
            "models": models, "created_at": at, "agent_count": agents,
        }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct Body {
    name: Option<String>,
    kind: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    models: Option<Vec<String>>,
}

fn hint(key: &str) -> String {
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

fn default_models(kind: &ProviderKind) -> Vec<String> {
    match kind {
        ProviderKind::Anthropic => {
            vec!["claude-opus-5-5".into(), "claude-sonnet-5-5".into(), "claude-haiku-5-5".into()]
        }
        ProviderKind::Echo => vec!["echo".into()],
        ProviderKind::OpenaiCompat => vec![],
    }
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let name = b.name.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| bad("name is required"))?;
    let kind = ProviderKind::parse(b.kind.as_deref().unwrap_or(""))
        .ok_or_else(|| bad("kind must be anthropic, openai_compat or echo"))?;
    let base_url = b.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    if kind == ProviderKind::OpenaiCompat && base_url.is_none() {
        return Err(bad("OpenAI-compatible providers need a base URL (e.g. http://host:11434/v1)"));
    }
    let key = b.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if kind == ProviderKind::Anthropic && key.is_none() {
        return Err(bad("an API key is required"));
    }
    let mut models = b.models.unwrap_or_default();
    if models.is_empty() {
        models = default_models(&kind);
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_credentials (id, org_id, name, kind, base_url, api_key_enc, key_hint, models, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(id)
    .bind(org)
    .bind(name)
    .bind(kind.as_str())
    .bind(&base_url)
    .bind(key.map(|k| st.crypto.seal(k.as_bytes())))
    .bind(key.map(hint))
    .bind(&models)
    .bind(actor.user_id)
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(org), By::User(&actor), "provider.create", name).await;
    Ok(Json(json!({ "id": id })))
}

async fn org_of(st: &AppState, id: Uuid) -> ApiResult<(Uuid, String)> {
    sqlx::query_as("SELECT org_id, name FROM provider_credentials WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("provider".into()))
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (org, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let key = b.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty());
    sqlx::query(
        "UPDATE provider_credentials SET name = COALESCE($2, name), base_url = COALESCE($3, base_url),
            api_key_enc = COALESCE($4, api_key_enc), key_hint = COALESCE($5, key_hint), models = COALESCE($6, models)
         WHERE id = $1",
    )
    .bind(id)
    .bind(b.name.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(b.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(key.map(|k| st.crypto.seal(k.as_bytes())))
    .bind(key.map(hint))
    .bind(b.models)
    .execute(&st.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, name) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    sqlx::query("DELETE FROM provider_credentials WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "provider.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// Check the credential works: list models where supported, else a one-token request.
pub async fn test(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let p: Provider = crate::runtime::provider_for(&st, Some(id)).await.map_err(|e| bad(e.to_string()))?;
    let started = std::time::Instant::now();
    match p.list_models().await {
        Ok(models) => {
            Ok(Json(json!({ "ok": true, "models": models, "latency_ms": started.elapsed().as_millis() as u64 })))
        }
        Err(list_err) => {
            let (models,): (Vec<String>,) = sqlx::query_as("SELECT models FROM provider_credentials WHERE id = $1")
                .bind(id)
                .fetch_one(&st.db)
                .await?;
            let model = models.first().cloned().ok_or_else(|| bad(format!("listing models failed: {list_err}")))?;
            let req = ChatRequest {
                model,
                system: String::new(),
                messages: vec![Message::user_text("ping")],
                tools: vec![],
                max_tokens: 16,
                effort: None,
            };
            match p.complete(req).await {
                Ok(_) => {
                    Ok(Json(json!({ "ok": true, "models": [], "latency_ms": started.elapsed().as_millis() as u64 })))
                }
                Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
            }
        }
    }
}
