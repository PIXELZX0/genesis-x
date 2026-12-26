use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    runtime::throttle::UseLimits,
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use gx_llm::{codex, ChatRequest, Message, Provider, ProviderKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    kind: String,
    base_url: Option<String>,
    region: Option<String>,
    key_hint: Option<String>,
    models: Vec<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    agents: i64,
    use_limits: Value,
    /// The plugin it comes from, and what that declares for it now.
    plugin_id: Option<Uuid>,
    plugin: Option<String>,
    plugin_enabled: Option<bool>,
    plugin_provider: Option<String>,
    declared: Option<Value>,
}

impl Row {
    fn json(self) -> Value {
        let kind = ProviderKind::parse(&self.kind);
        let can = |f: fn(&ProviderKind) -> bool| kind.as_ref().is_some_and(f);
        let plugin = self.plugin_id.map(|id| {
            let title = self.declared.as_ref().and_then(|d| d["title"].as_str()).or(self.plugin_provider.as_deref());
            json!({
                "id": id, "name": self.plugin, "enabled": self.plugin_enabled, "provider": self.plugin_provider,
                "title": title,
                // The installed version no longer has this provider.
                "missing": self.declared.is_none(),
            })
        });
        json!({
            "id": self.id, "name": self.name, "kind": self.kind, "base_url": self.base_url, "region": self.region,
            "key_hint": self.key_hint, "models": self.models, "created_at": self.created_at,
            "agent_count": self.agents, "limits": self.use_limits,
            "embeds": can(ProviderKind::embeds),
            "chats": can(ProviderKind::chats),
            "transcribes": can(ProviderKind::transcribes),
            "transcribes_live": can(ProviderKind::transcribes_live),
            "speaks": can(ProviderKind::speaks),
            "decides": can(ProviderKind::decides),
            "decision_model": kind.as_ref().and_then(ProviderKind::default_decision_model),
            "plugin": plugin,
        })
    }
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, p.name, p.kind, p.base_url, p.region, p.key_hint, p.models, p.created_at,
                (SELECT COUNT(*) FROM agents a WHERE a.credential_id = p.id) AS agents, p.use_limits,
                p.plugin_id, g.name AS plugin, g.enabled AS plugin_enabled, p.plugin_provider,
                g.providers -> p.plugin_provider AS declared
         FROM provider_credentials p LEFT JOIN agent_plugins g ON g.id = p.plugin_id WHERE p.org_id = $1 ORDER BY p.created_at",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows.into_iter().map(Row::json).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct Body {
    name: Option<String>,
    kind: Option<String>,
    base_url: Option<String>,
    region: Option<String>,
    api_key: Option<String>,
    models: Option<Vec<String>>,
    /// How much it may be used; replaces all of the limits.
    limits: Option<UseLimits>,
    /// For kind `plugin`: the plugin installed for the organization, and which of its
    /// providers.
    plugin_id: Option<Uuid>,
    plugin_provider: Option<String>,
}

fn trimmed(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn default_models(kind: ProviderKind) -> Vec<String> {
    match kind {
        ProviderKind::Anthropic => {
            vec!["claude-opus-5-5".into(), "claude-sonnet-5-5".into(), "claude-haiku-5-5".into()]
        }
        ProviderKind::Echo => vec!["echo".into()],
        _ => vec![],
    }
}

/// Largest model listing kept as a provider's model menu; bigger catalogs (OpenRouter,
/// gateways) stay empty and agents type a model id.
const MAX_LISTED_MODELS: usize = 60;

/// Ask the endpoint which models it serves, with their limits.
async fn list_endpoint(p: &Provider) -> Option<Vec<gx_llm::ModelInfo>> {
    match tokio::time::timeout(Duration::from_secs(15), p.model_info()).await {
        Ok(Ok(models)) => Some(models),
        _ => None,
    }
}

/// The model menu from an endpoint's list: empty when the list is too long to be one.
fn menu(models: &[gx_llm::ModelInfo]) -> Vec<String> {
    let mut ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
    ids.sort();
    ids.dedup();
    if ids.len() > MAX_LISTED_MODELS {
        ids.clear();
    }
    ids
}

/// Read the provider's model list in the background and keep the limits it reports.
fn refresh_limits(st: &AppState, id: Uuid) {
    let st = st.clone();
    tokio::spawn(async move {
        if let Err(e) = crate::runtime::limits::refresh(&st, id).await {
            tracing::debug!(%id, "could not read the model list: {e}");
        }
    });
}

struct NewProvider {
    name: String,
    kind: ProviderKind,
    base_url: Option<String>,
    region: Option<String>,
    secret: Option<String>,
    models: Vec<String>,
    limits: UseLimits,
    plugin: Option<FromPlugin>,
}

/// The plugin's provider a new provider uses.
struct FromPlugin {
    id: Uuid,
    provider: String,
    api: gx_llm::CustomApi,
}

/// A provider a plugin offers. Only plugins installed for the whole organization count:
/// providers and their keys are the organization's.
async fn from_plugin(st: &AppState, org: Uuid, id: Uuid, provider: &str) -> ApiResult<FromPlugin> {
    let (name, decl): (String, Option<Value>) = sqlx::query_as(
        "SELECT name, providers -> $3 FROM agent_plugins WHERE id = $1 AND org_id = $2 AND agent_id IS NULL AND enabled",
    )
    .bind(id)
    .bind(org)
    .bind(provider)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| bad("the plugin is not installed for the organization, or is turned off"))?;
    let decl = decl.ok_or_else(|| bad(format!("the plugin {name} has no provider {provider:?}")))?;
    let api = crate::plugins::provider_api(&name, provider, &decl).map_err(bad)?;
    Ok(FromPlugin { id, provider: provider.to_string(), api })
}

/// `GET /api/orgs/{org}/plugin-providers`: the providers that plugins installed for the
/// whole organization offer, for Add provider.
pub async fn plugin_types(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<(Uuid, String, Value)> = sqlx::query_as(
        "SELECT id, name, providers FROM agent_plugins
         WHERE org_id = $1 AND agent_id IS NULL AND enabled AND providers <> '{}' ORDER BY name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let mut out = Vec::new();
    for (id, plugin, providers) in rows {
        for (name, decl) in providers.as_object().into_iter().flatten() {
            let Ok(api) = crate::plugins::provider_api(&plugin, name, decl) else { continue };
            out.push(json!({
                "plugin_id": id,
                "plugin": plugin,
                "provider": name,
                "title": api.title.as_deref().unwrap_or(name),
                "description": api.description,
                "api": api.api,
                "base_url": api.base_url,
                "key": api.key,
                "models": api.models.iter().map(|m| &m.id).collect::<Vec<_>>(),
                "lists_models": api.lists_models(),
            }));
        }
    }
    Ok(Json(json!(out)))
}

async fn insert(st: &AppState, actor: &Actor, org: Uuid, mut p: NewProvider) -> ApiResult<Uuid> {
    if p.models.is_empty() {
        p.models = match &p.plugin {
            Some(g) => g.api.models.iter().map(|m| m.id.clone()).collect(),
            None => default_models(p.kind),
        };
    }
    let mut listed = None;
    if p.models.is_empty() {
        let probe = Provider {
            kind: p.kind,
            base_url: p.base_url.clone(),
            api_key: p.secret.clone(),
            region: p.region.clone(),
            custom: p.plugin.as_ref().map(|g| g.api.clone().into()),
        };
        listed = list_endpoint(&probe).await;
        p.models = listed.as_deref().map(menu).unwrap_or_default();
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_credentials (id, org_id, name, kind, base_url, region, api_key_enc, key_hint, models, created_by, use_limits,
                                           plugin_id, plugin_provider)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
    )
    .bind(id)
    .bind(org)
    .bind(&p.name)
    .bind(p.kind.as_str())
    .bind(&p.base_url)
    .bind(&p.region)
    .bind(p.secret.as_deref().map(|k| st.crypto.seal(k.as_bytes())))
    .bind(p.secret.as_deref().map(|k| gx_llm::secret_hint(p.kind, k)))
    .bind(&p.models)
    .bind(actor.user_id)
    .bind(json!(p.limits))
    .bind(p.plugin.as_ref().map(|g| g.id))
    .bind(p.plugin.as_ref().map(|g| &g.provider))
    .execute(&st.db)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => bad("a provider with this name already exists"),
        e => e.into(),
    })?;
    // What the plugin says of its models holds until the API's own list is read.
    if let (None, Some(g)) = (&listed, &p.plugin) {
        crate::runtime::limits::store(st, id, &g.api.known_models()).await?;
    }
    match listed {
        Some(models) => crate::runtime::limits::store(st, id, &models).await?,
        None if p.kind != ProviderKind::Echo => refresh_limits(st, id),
        None => {}
    }
    audit::record(&st.db, Some(org), By::User(actor), "provider.create", &p.name).await;
    Ok(id)
}

fn check_secret(kind: ProviderKind, key: &str) -> ApiResult<String> {
    gx_llm::normalize_secret(kind, key).map_err(|e| match e {
        gx_llm::LlmError::Config(m) => bad(m),
        e => bad(e.to_string()),
    })
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let name = trimmed(b.name.as_deref()).ok_or_else(|| bad("name is required"))?;
    let kind = ProviderKind::parse(b.kind.as_deref().unwrap_or(""))
        .ok_or_else(|| bad(format!("kind must be one of: {}", ProviderKind::all().collect::<Vec<_>>().join(", "))))?;
    let base_url = trimmed(b.base_url.as_deref());
    let plugin = match (kind, b.plugin_id, trimmed(b.plugin_provider.as_deref())) {
        (ProviderKind::Plugin, Some(id), Some(p)) => Some(from_plugin(&st, org, id, &p).await?),
        (ProviderKind::Plugin, ..) => return Err(bad("a plugin's provider needs plugin_id and plugin_provider")),
        _ => None,
    };
    if plugin.as_ref().is_some_and(|g| g.api.base_url.is_none()) && base_url.is_none() {
        return Err(bad("this provider needs a base URL"));
    }
    if kind.needs_base_url() && base_url.is_none() {
        return Err(bad("OpenAI-compatible providers need a base URL (e.g. http://host:11434/v1)"));
    }
    let secret = match trimmed(b.api_key.as_deref()) {
        Some(k) => Some(check_secret(kind, &k)?),
        None if kind.needs_secret() || plugin.as_ref().is_some_and(|g| g.api.key.required) => {
            return Err(bad(match kind {
                ProviderKind::ChatgptCodex => "sign in with ChatGPT, or paste the tokens from ~/.codex/auth.json",
                ProviderKind::Vertex => "service-account key JSON or an API key is required",
                ProviderKind::Bedrock => "a Bedrock API key or AWS access keys are required",
                _ => "an API key is required",
            }));
        }
        None => None,
    };
    let region = if kind.uses_region() { trimmed(b.region.as_deref()) } else { None };
    let models = b.models.unwrap_or_default().into_iter().filter(|m| !m.trim().is_empty()).collect();
    let limits = b.limits.unwrap_or_default();
    limits.validate().map_err(bad)?;
    let id =
        insert(&st, &actor, org, NewProvider { name, kind, base_url, region, secret, models, limits, plugin }).await?;
    Ok(Json(json!({ "id": id })))
}

async fn org_of(st: &AppState, id: Uuid) -> ApiResult<(Uuid, String, String)> {
    sqlx::query_as("SELECT org_id, name, kind FROM provider_credentials WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("provider".into()))
}

async fn store_secret(st: &AppState, id: Uuid, kind: ProviderKind, secret: &str) -> ApiResult<()> {
    sqlx::query("UPDATE provider_credentials SET api_key_enc = $2, key_hint = $3 WHERE id = $1")
        .bind(id)
        .bind(st.crypto.seal(secret.as_bytes()))
        .bind(gx_llm::secret_hint(kind, secret))
        .execute(&st.db)
        .await?;
    Ok(())
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (org, name, kind) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let kind = ProviderKind::parse(&kind).ok_or_else(|| bad(format!("unknown provider kind {kind}")))?;
    if let Some(l) = &b.limits {
        l.validate().map_err(bad)?;
    }
    let new_key = trimmed(b.api_key.as_deref());
    if let Some(k) = &new_key {
        store_secret(&st, id, kind, &check_secret(kind, k)?).await?;
    }
    let endpoint_changed =
        new_key.is_some() || trimmed(b.base_url.as_deref()).is_some() || trimmed(b.region.as_deref()).is_some();
    sqlx::query(
        "UPDATE provider_credentials SET name = COALESCE($2, name), base_url = COALESCE($3, base_url),
            region = COALESCE($4, region), models = COALESCE($5, models), use_limits = COALESCE($6, use_limits)
         WHERE id = $1",
    )
    .bind(id)
    .bind(trimmed(b.name.as_deref()))
    .bind(trimmed(b.base_url.as_deref()))
    .bind(if kind.uses_region() { trimmed(b.region.as_deref()) } else { None })
    .bind(b.models)
    .bind(b.limits.as_ref().map(|l| json!(l)))
    .execute(&st.db)
    .await?;
    if let Some(l) = b.limits {
        st.runtime.throttle.set_limits(id, l);
        audit::record(&st.db, Some(org), By::User(&actor), "provider.limits", &name).await;
    }
    if endpoint_changed && kind != ProviderKind::Echo {
        refresh_limits(&st, id);
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, name, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    sqlx::query("DELETE FROM provider_credentials WHERE id = $1").bind(id).execute(&st.db).await?;
    st.runtime.throttle.forget(id);
    // Runs skip its models in the model rules; agents that showed one show the next.
    super::model_rules::sync_agents(&mut *st.db.acquire().await?, org).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "provider.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// Check the credential works: list models where supported, else a one-token request.
pub async fn test(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (org, _, _) = org_of(&st, id).await?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let p: Provider = match crate::runtime::provider_for(&st, Some(id)).await {
        Ok(p) => p,
        Err(e) => return Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    };
    let started = std::time::Instant::now();
    let listed = if p.lists_models() {
        p.model_info().await
    } else {
        Err(gx_llm::LlmError::Config("this provider has no model list; add a model to test it with".into()))
    };
    match listed {
        Ok(models) => {
            let latency = started.elapsed().as_millis() as u64;
            crate::runtime::limits::store(&st, id, &models).await?;
            let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
            Ok(Json(json!({ "ok": true, "models": ids, "limits": models, "latency_ms": latency })))
        }
        Err(list_err) => {
            let (models,): (Vec<String>,) = sqlx::query_as("SELECT models FROM provider_credentials WHERE id = $1")
                .bind(id)
                .fetch_one(&st.db)
                .await?;
            let Some(model) = models.first().cloned() else {
                return Ok(Json(json!({ "ok": false, "error": format!("listing models failed: {list_err}") })));
            };
            let req = ChatRequest {
                model,
                system: String::new(),
                messages: vec![Message::user_text("ping")],
                tools: vec![],
                max_tokens: 16,
                effort: None,
                session_id: Some(format!("test-{id}")),
                long_cache: false,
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

/// Start a ChatGPT device-code sign-in for a Codex provider.
pub async fn chatgpt_device_start(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let code = codex::device_start().await.map_err(|e| bad(format!("could not start ChatGPT sign-in: {e}")))?;
    Ok(Json(json!(code)))
}

#[derive(Deserialize)]
pub struct DevicePoll {
    device_auth_id: String,
    user_code: String,
    /// Re-sign-in for an existing provider instead of creating one.
    provider_id: Option<Uuid>,
    name: Option<String>,
    models: Option<Vec<String>>,
}

/// Check a device-code sign-in; on success create (or update) the Codex provider.
pub async fn chatgpt_device_poll(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<DevicePoll>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let tokens = match codex::device_poll(&b.device_auth_id, &b.user_code).await {
        Ok(None) => return Ok(Json(json!({ "status": "pending" }))),
        Ok(Some(t)) => t,
        Err(e) => return Err(bad(format!("ChatGPT sign-in failed: {e}"))),
    };
    let secret = tokens.to_json();
    if let Some(id) = b.provider_id {
        let (p_org, name, kind) = org_of(&st, id).await?;
        if p_org != org || kind != ProviderKind::ChatgptCodex.as_str() {
            return Err(bad("not a ChatGPT provider of this organization"));
        }
        store_secret(&st, id, ProviderKind::ChatgptCodex, &secret).await?;
        audit::record(&st.db, Some(org), By::User(&actor), "provider.signin", &name).await;
        return Ok(Json(json!({ "status": "done", "id": id })));
    }
    let name = trimmed(b.name.as_deref()).unwrap_or_else(|| "ChatGPT".into());
    let models = b.models.unwrap_or_default().into_iter().filter(|m| !m.trim().is_empty()).collect();
    let new = NewProvider {
        name,
        kind: ProviderKind::ChatgptCodex,
        base_url: None,
        region: None,
        secret: Some(secret),
        models,
        limits: UseLimits::default(),
        plugin: None,
    };
    let id = insert(&st, &actor, org, new).await?;
    Ok(Json(json!({ "status": "done", "id": id })))
}

// ---- Embeddings ----

pub async fn get_embedding(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let row: Option<(Option<Uuid>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT o.embedding_credential_id, o.embedding_model, p.name, p.kind FROM organizations o
         LEFT JOIN provider_credentials p ON p.id = o.embedding_credential_id WHERE o.id = $1",
    )
    .bind(org)
    .fetch_optional(&st.db)
    .await?;
    let (cred, model, name, kind) = row.ok_or_else(|| AppError::NotFound("organization".into()))?;
    let defaults: serde_json::Map<String, Value> = ProviderKind::all()
        .filter_map(ProviderKind::parse)
        .filter(|k| k.embeds())
        .map(|k| (k.as_str().to_string(), json!(k.default_embedding_model())))
        .collect();
    Ok(Json(json!({
        "credential_id": cred,
        "model": model,
        "provider": cred.map(|id| json!({ "id": id, "name": name, "kind": kind })),
        "defaults": defaults,
    })))
}

#[derive(Deserialize)]
pub struct EmbeddingBody {
    /// The provider to embed with; null turns embeddings off.
    credential_id: Option<Uuid>,
    model: Option<String>,
}

pub async fn set_embedding(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<EmbeddingBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let Some(cred) = b.credential_id else {
        sqlx::query("UPDATE organizations SET embedding_credential_id = NULL, embedding_model = NULL WHERE id = $1")
            .bind(org)
            .execute(&st.db)
            .await?;
        audit::record(&st.db, Some(org), By::User(&actor), "org.embedding.off", "").await;
        return Ok(Json(json!({ "ok": true })));
    };
    let (owner, name, kind) = org_of(&st, cred).await?;
    if owner != org {
        return Err(AppError::NotFound("provider".into()));
    }
    let kind = ProviderKind::parse(&kind).ok_or_else(|| bad("unknown provider kind"))?;
    if !kind.embeds() {
        return Err(bad(format!("{name} ({}) does not offer embeddings", kind.as_str())));
    }
    let model = trimmed(b.model.as_deref())
        .or_else(|| kind.default_embedding_model().map(String::from))
        .ok_or_else(|| bad("enter an embedding model id"))?;
    // Check the model's type and embed a sample, so a wrong model or key fails here, not
    // on the agent's first search.
    let provider = crate::runtime::provider_for(&st, Some(cred)).await.map_err(|e| bad(e.to_string()))?;
    provider.catalog().await.check(&model, gx_llm::ModelType::Embedding).map_err(bad)?;
    let v = tokio::time::timeout(
        Duration::from_secs(30),
        provider.embed(&model, gx_llm::EmbedTask::Document, &["Genesis X embedding check".into()]),
    )
    .await
    .map_err(|_| bad("the embedding request timed out"))?
    .map_err(|e| bad(format!("{model}: {e}")))?;
    sqlx::query("UPDATE organizations SET embedding_credential_id = $2, embedding_model = $3 WHERE id = $1")
        .bind(org)
        .bind(cred)
        .bind(&model)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(org), By::User(&actor), "org.embedding.set", &format!("{name} · {model}")).await;
    Ok(Json(json!({ "ok": true, "model": model, "dimensions": v.first().map(Vec::len).unwrap_or(0) })))
}

// ---- Usage and limits

/// How long a provider's own account of its limits is reused before asking again.
const QUOTA_TTL: Duration = Duration::from_secs(60);
/// The least time between two asks, also when someone presses refresh.
const QUOTA_MIN: Duration = Duration::from_secs(10);

type QuotaResult = Result<Option<gx_llm::Quota>, String>;

fn quota_cache() -> &'static std::sync::Mutex<
    std::collections::HashMap<Uuid, (std::time::Instant, chrono::DateTime<chrono::Utc>, QuotaResult)>,
> {
    static C: std::sync::OnceLock<
        std::sync::Mutex<
            std::collections::HashMap<Uuid, (std::time::Instant, chrono::DateTime<chrono::Utc>, QuotaResult)>,
        >,
    > = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// What the provider says is left, from the cache when it is fresh enough.
async fn quota(st: &AppState, id: Uuid, refresh: bool) -> (chrono::DateTime<chrono::Utc>, QuotaResult) {
    let fresh = if refresh { QUOTA_MIN } else { QUOTA_TTL };
    if let Some((at, when, q)) = quota_cache().lock().unwrap().get(&id) {
        if at.elapsed() < fresh {
            return (*when, q.clone());
        }
    }
    let q = match crate::runtime::provider_for(st, Some(id)).await {
        Ok(p) => p.quota().await.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let now = chrono::Utc::now();
    quota_cache().lock().unwrap().insert(id, (std::time::Instant::now(), now, q.clone()));
    (now, q)
}

#[derive(Deserialize)]
pub struct UsageQuery {
    #[serde(default)]
    refresh: bool,
}

type UsageRow = (Uuid, String, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64);

/// Each provider's use over the last 5 hours, 7 days and 30 days, counted from the
/// calls Genesis X made, and for ChatGPT (Codex), OpenCode Go and Venice what the
/// provider itself reports: its 5-hour, weekly and monthly windows, or the balance.
pub async fn usage(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    axum::extract::Query(q): axum::extract::Query<UsageQuery>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let window = |alias: &str, w: &str| {
        format!(
            "CROSS JOIN LATERAL (
               SELECT COUNT(*) AS n, COALESCE(SUM(input_tokens), 0)::BIGINT AS i, COALESCE(SUM(output_tokens), 0)::BIGINT AS o,
                      COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS c
               FROM provider_usage WHERE credential_id = p.id AND at > now() - interval '{w}') {alias}"
        )
    };
    let rows: Vec<UsageRow> = sqlx::query_as(&format!(
        "SELECT p.id, p.kind, h.n, h.i, h.o, h.c, w.n, w.i, w.o, w.c, m.n, m.i, m.o, m.c
         FROM provider_credentials p {} {} {}
         WHERE p.org_id = $1 ORDER BY p.created_at",
        window("h", "5 hours"),
        window("w", "7 days"),
        window("m", "30 days")
    ))
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let quotas = futures::future::join_all(rows.iter().map(|r| {
        let st = st.clone();
        let reports = ProviderKind::parse(&r.1).is_some_and(|k| k.reports_quota());
        async move {
            if reports {
                Some(quota(&st, r.0, q.refresh).await)
            } else {
                None
            }
        }
    }))
    .await;
    let t = |r: i64, i: i64, o: i64, c: i64| json!({ "requests": r, "input_tokens": i, "output_tokens": o, "cache_read_tokens": c });
    Ok(Json(json!(rows
        .iter()
        .zip(quotas)
        .map(|(r, q)| {
            let (checked, quota, error) = match q {
                Some((at, Ok(v))) => (Some(at), v, None),
                Some((at, Err(e))) => (Some(at), None, Some(e)),
                None => (None, None, None),
            };
            json!({
                "id": r.0,
                "kind": r.1,
                "usage": {
                    "five_hours": t(r.2, r.3, r.4, r.5),
                    "week": t(r.6, r.7, r.8, r.9),
                    "month": t(r.10, r.11, r.12, r.13),
                },
                // Now and in the last minute, for the limits set here.
                "load": st.runtime.throttle.load(r.0),
                "quota": quota,
                "quota_error": error,
                "checked_at": checked,
            })
        })
        .collect::<Vec<_>>())))
}

#[cfg(test)]
mod kind_tests {
    /// The database refuses a provider kind its check constraint does not list: the
    /// newest migration that sets the constraint must name every kind the code knows.
    #[test]
    fn database_allows_every_kind() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations");
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok().map(|e| e.path())).collect();
        files.sort();
        let sql = files
            .iter()
            .rev()
            .map(|f| std::fs::read_to_string(f).unwrap())
            .find(|s| s.contains("ADD CONSTRAINT provider_credentials_kind_check"))
            .unwrap();
        let check = &sql[sql.rfind("ADD CONSTRAINT provider_credentials_kind_check").unwrap()..];
        let check = &check[..check.find(";").unwrap()];
        for k in gx_llm::ProviderKind::all() {
            assert!(check.contains(&format!("'{k}'")), "{k} is missing from provider_credentials_kind_check");
        }
    }
}
