//! Model rules: graphs of models agents run on instead of one model (see
//! `runtime::rule_graph` and `runtime::models`). Admins draw them; every member sees them
//! and may pick one for an agent they manage.
use super::agents::check_credential;
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    runtime::{
        route,
        rule_graph::{Graph, Kind},
    },
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use gx_llm::{Catalog, ModelType, ProviderKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

fn graph(v: Value) -> ApiResult<Graph> {
    serde_json::from_value(v).map_err(|e| AppError::Internal(e.into()))
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rules: Vec<(Uuid, String, Value, i64)> = sqlx::query_as(
        "SELECT r.id, r.name, r.graph, (SELECT COUNT(*) FROM agents a WHERE a.model_rule_id = r.id)
         FROM model_rules r WHERE r.org_id = $1 ORDER BY r.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let providers: Vec<(Uuid, String, String)> =
        sqlx::query_as("SELECT id, name, kind FROM provider_credentials WHERE org_id = $1")
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    let providers: HashMap<Uuid, (String, String)> = providers.into_iter().map(|(id, n, k)| (id, (n, k))).collect();
    let mut out = Vec::new();
    for (id, name, g, agents) in rules {
        let g = graph(g)?;
        // Those requests can reach. The ones of a deleted provider are skipped by runs.
        let models: Vec<Value> = g
            .models()
            .into_iter()
            .filter_map(|(c, model)| {
                let (provider, kind) = providers.get(&c)?;
                Some(json!({ "credential_id": c, "provider": provider, "kind": kind, "model": model }))
            })
            .collect();
        out.push(json!({ "id": id, "name": name, "graph": g, "models": models, "agent_count": agents }));
    }
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
pub struct Body {
    name: String,
    graph: Graph,
}

async fn check(st: &AppState, org: Uuid, b: &mut Body) -> ApiResult<()> {
    b.name = b.name.trim().to_string();
    if b.name.is_empty() || b.name.chars().count() > 64 {
        return Err(bad("name must be 1–64 characters"));
    }
    b.graph.check().map_err(bad)?;
    for c in b.graph.credentials() {
        check_credential(st, org, c).await?;
    }
    for (c, model) in b.graph.deciders() {
        check_decider(st, org, c, model).await?;
    }
    Ok(())
}

/// Refuse a router's model that is not a System One model, as far as its provider and its
/// name tell: asked in a run it would only fail, and every request would go the `else` way.
async fn check_decider(st: &AppState, org: Uuid, credential: Uuid, model: &str) -> ApiResult<()> {
    let (name, kind): (String, String) =
        sqlx::query_as("SELECT name, kind FROM provider_credentials WHERE id = $1 AND org_id = $2")
            .bind(credential)
            .bind(org)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| bad("unknown provider"))?;
    let kind = ProviderKind::parse(&kind)
        .filter(ProviderKind::decides)
        .ok_or_else(|| bad(format!("{name} has no System One models to route with")))?;
    Catalog::by_name(kind).check(model, ModelType::Decision).map_err(bad)
}

fn taken(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => bad("a model rule with this name already exists"),
        e => e.into(),
    }
}

/// The models of a rule whose providers are still there, the first one first.
async fn usable(db: &mut sqlx::PgConnection, org: Uuid, g: &Graph) -> sqlx::Result<Option<(Uuid, String)>> {
    let there: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM provider_credentials WHERE org_id = $1").bind(org).fetch_all(db).await?;
    Ok(g.models().into_iter().find(|(c, _)| there.contains(c)).map(|(c, m)| (c, m.to_string())))
}

/// The first model of a rule of the organization.
pub async fn first_model(st: &AppState, org: Uuid, rule: Uuid) -> ApiResult<(Uuid, String)> {
    let g: Value = sqlx::query_scalar("SELECT graph FROM model_rules WHERE id = $1 AND org_id = $2")
        .bind(rule)
        .bind(org)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| bad("unknown model rule"))?;
    usable(&mut *st.db.acquire().await?, org, &graph(g)?)
        .await?
        .ok_or_else(|| bad("this model rule has no models left; add one first"))
}

/// An agent on a rule also carries the rule's first model as its own: what clients that do
/// not know rules show, and what it runs on once the rule is deleted.
pub async fn sync_agents(db: &mut sqlx::PgConnection, org: Uuid) -> ApiResult<()> {
    let rules: Vec<(Uuid, Value)> =
        sqlx::query_as("SELECT id, graph FROM model_rules WHERE org_id = $1").bind(org).fetch_all(&mut *db).await?;
    for (id, g) in rules {
        let Some((credential, model)) = usable(&mut *db, org, &graph(g)?).await? else { continue };
        sqlx::query(
            "UPDATE agents SET credential_id = $2, model = $3
             WHERE model_rule_id = $1 AND (credential_id, model) IS DISTINCT FROM ($2, $3)",
        )
        .bind(id)
        .bind(credential)
        .bind(model)
        .execute(&mut *db)
        .await?;
    }
    Ok(())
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
    sqlx::query("INSERT INTO model_rules (id, org_id, name, graph, created_by) VALUES ($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(org)
        .bind(&b.name)
        .bind(json!(b.graph))
        .bind(actor.user_id)
        .execute(&st.db)
        .await
        .map_err(taken)?;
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
    sqlx::query("UPDATE model_rules SET name = $2, graph = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&b.name)
        .bind(json!(b.graph))
        .execute(&mut *tx)
        .await
        .map_err(taken)?;
    sync_agents(&mut tx, org).await?;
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

#[derive(Deserialize)]
pub struct TryRouter {
    /// The router as it is in a graph, `type` included.
    router: Kind,
    /// A message to route.
    text: String,
}

/// Ask a router where it would send a message, before or without saving it. Like testing a
/// provider this does not count toward the provider's limits.
pub async fn try_router(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(mut b): Json<TryRouter>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    b.router.check().map_err(bad)?;
    let (Some(question), Kind::Router { credential_id, model, .. }) = (route::question(&b.router), &b.router) else {
        return Err(bad("router must be a router node"));
    };
    check_decider(&st, org, *credential_id, model).await?;
    let provider = crate::runtime::provider_for(&st, Some(*credential_id)).await.map_err(|e| bad(e.to_string()))?;
    let state = route::request(&b.text);
    let started = std::time::Instant::now();
    let (answers, _) =
        tokio::time::timeout(route::LONGEST, provider.decide(model, &state, std::slice::from_ref(&question)))
            .await
            .map_err(|_| bad(format!("{model} did not answer within {} seconds", route::LONGEST.as_secs())))?
            .map_err(|e| bad(format!("{model}: {e}")))?;
    Ok(Json(json!({ "probabilities": answers[0], "latency_ms": started.elapsed().as_millis() as u64 })))
}
