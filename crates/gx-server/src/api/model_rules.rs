//! Model rules: named groups of models agents run on instead of one model (see
//! `runtime::models`). Admins write them; every member sees them and may pick one for an
//! agent they manage.
use super::agents::check_credential;
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    runtime::models::{OnLimit, Strategy},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

const MAX_MODELS: usize = 10;
const MAX_WEIGHT: i32 = 100;

type ModelRow = (Uuid, Uuid, String, String, String, i32);

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rules: Vec<(Uuid, String, String, String, i64)> = sqlx::query_as(
        "SELECT r.id, r.name, r.strategy, r.on_limit, (SELECT COUNT(*) FROM agents a WHERE a.model_rule_id = r.id)
         FROM model_rules r WHERE r.org_id = $1 ORDER BY r.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let rows: Vec<ModelRow> = sqlx::query_as(
        "SELECT m.rule_id, m.credential_id, p.name, p.kind, m.model, m.weight FROM model_rule_models m
         JOIN model_rules r ON r.id = m.rule_id JOIN provider_credentials p ON p.id = m.credential_id
         WHERE r.org_id = $1 ORDER BY m.position",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let mut models: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for (rule, credential, provider, kind, model, weight) in rows {
        models.entry(rule).or_default().push(json!({
            "credential_id": credential, "provider": provider, "kind": kind, "model": model, "weight": weight,
        }));
    }
    Ok(Json(json!(rules
        .into_iter()
        .map(|(id, name, strategy, on_limit, agents)| json!({
            "id": id, "name": name, "strategy": strategy, "on_limit": on_limit,
            "models": models.remove(&id).unwrap_or_default(), "agent_count": agents,
        }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct Body {
    name: String,
    strategy: Strategy,
    #[serde(default = "next")]
    on_limit: OnLimit,
    models: Vec<ModelBody>,
}

fn next() -> OnLimit {
    OnLimit::Next
}

#[derive(Deserialize)]
struct ModelBody {
    credential_id: Uuid,
    model: String,
    /// How often `balance` picks it, next to the other models' weights.
    #[serde(default = "one")]
    weight: i32,
}

fn one() -> i32 {
    1
}

async fn check(st: &AppState, org: Uuid, b: &mut Body) -> ApiResult<()> {
    b.name = b.name.trim().to_string();
    if b.name.is_empty() || b.name.chars().count() > 64 {
        return Err(bad("name must be 1–64 characters"));
    }
    if b.models.is_empty() || b.models.len() > MAX_MODELS {
        return Err(bad(format!("a model rule has 1 to {MAX_MODELS} models")));
    }
    for i in 0..b.models.len() {
        let model = b.models[i].model.trim().to_string();
        if model.is_empty() {
            return Err(bad("every entry of a model rule needs a model"));
        }
        if !(1..=MAX_WEIGHT).contains(&b.models[i].weight) {
            return Err(bad(format!("weights must be between 1 and {MAX_WEIGHT}")));
        }
        let credential = b.models[i].credential_id;
        if b.models[..i].iter().any(|m| m.credential_id == credential && m.model == model) {
            return Err(bad(format!("{model} is in the rule twice")));
        }
        check_credential(st, org, credential).await?;
        b.models[i].model = model;
    }
    Ok(())
}

fn taken(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => bad("a model rule with this name already exists"),
        e => e.into(),
    }
}

async fn put_models(tx: &mut sqlx::PgConnection, rule: Uuid, models: &[ModelBody]) -> ApiResult<()> {
    sqlx::query("DELETE FROM model_rule_models WHERE rule_id = $1").bind(rule).execute(&mut *tx).await?;
    for (i, m) in models.iter().enumerate() {
        sqlx::query(
            "INSERT INTO model_rule_models (rule_id, position, credential_id, model, weight) VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(rule)
        .bind(i as i32)
        .bind(m.credential_id)
        .bind(&m.model)
        .bind(m.weight)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// The first model of a rule of the organization.
pub async fn first_model(st: &AppState, org: Uuid, rule: Uuid) -> ApiResult<(Uuid, String)> {
    let row: Option<(Option<Uuid>, Option<String>)> = sqlx::query_as(
        "SELECT m.credential_id, m.model FROM model_rules r LEFT JOIN model_rule_models m ON m.rule_id = r.id
         WHERE r.id = $1 AND r.org_id = $2 ORDER BY m.position LIMIT 1",
    )
    .bind(rule)
    .bind(org)
    .fetch_optional(&st.db)
    .await?;
    match row {
        Some((Some(c), Some(m))) => Ok((c, m)),
        Some(_) => Err(bad("this model rule has no models left; add one first")),
        None => Err(bad("unknown model rule")),
    }
}

/// An agent on a rule also carries the rule's first model as its own: what clients that do
/// not know rules show, and what it runs on once the rule is deleted.
pub async fn sync_agents(db: impl sqlx::PgExecutor<'_>, org: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE agents a SET credential_id = m.credential_id, model = m.model
         FROM (SELECT DISTINCT ON (rule_id) rule_id, credential_id, model FROM model_rule_models
               ORDER BY rule_id, position) m
         WHERE a.org_id = $1 AND a.model_rule_id = m.rule_id
           AND (a.credential_id, a.model) IS DISTINCT FROM (m.credential_id, m.model)",
    )
    .bind(org)
    .execute(db)
    .await
    .map(|_| ())
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(mut b): Json<Body>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    check(&st, org, &mut b).await?;
    let id = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO model_rules (id, org_id, name, strategy, on_limit, created_by) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(org)
    .bind(&b.name)
    .bind(b.strategy.as_str())
    .bind(b.on_limit.as_str())
    .bind(actor.user_id)
    .execute(&mut *tx)
    .await
    .map_err(taken)?;
    put_models(&mut tx, id, &b.models).await?;
    tx.commit().await?;
    audit::record(&st.db, Some(org), By::User(&actor), "model_rule.create", &b.name).await;
    Ok(Json(json!({ "id": id })))
}

async fn org_of(st: &AppState, id: Uuid) -> ApiResult<(Uuid, String)> {
    sqlx::query_as("SELECT org_id, name FROM model_rules WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("model rule".into()))
}

/// Replace a rule. Runs under way keep the models they started with.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(mut b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (org, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    check(&st, org, &mut b).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE model_rules SET name = $2, strategy = $3, on_limit = $4, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&b.name)
        .bind(b.strategy.as_str())
        .bind(b.on_limit.as_str())
        .execute(&mut *tx)
        .await
        .map_err(taken)?;
    put_models(&mut tx, id, &b.models).await?;
    sync_agents(&mut *tx, org).await?;
    tx.commit().await?;
    audit::record(&st.db, Some(org), By::User(&actor), "model_rule.update", &b.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// Delete a rule; its agents go on with its first model.
pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, name) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    sqlx::query("DELETE FROM model_rules WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "model_rule.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}
