//! The vault (see [`crate::vault`]): people's logins, passkeys and API keys, which
//! agents they are given to, and the passkey ceremonies of the iOS app's AutoFill.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, forbidden, ApiResult, AppError},
    rbac::{org_access, Access, Res},
    state::AppState,
    vault::{self, Item, Totp, ITEM_COLS},
    webauthn::from_b64url,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

fn conflict(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            AppError::Conflict("a vault item with this name already exists here".into())
        }
        e => e.into(),
    }
}

fn not_found() -> AppError {
    AppError::NotFound("vault item".into())
}

/// An item the caller may see, with the access that decided it.
async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Item, Access)> {
    vault::require_unlocked(st, actor).await?;
    let it = vault::fetch(&st.db, id).await?.ok_or_else(not_found)?;
    let acc = org_access(&st.db, actor, it.org_id).await?;
    if !vault::can_see(&acc, &it) {
        return Err(not_found());
    }
    Ok((it, acc))
}

async fn load_managed(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Item, Access)> {
    let (it, acc) = load(st, actor, id).await?;
    if !vault::can_manage(&acc, &it) {
        return Err(forbidden());
    }
    Ok((it, acc))
}

/// Items as the panel and the app list them: what they are, never their secrets.
async fn items_json(st: &AppState, acc: &Access, items: &[Item]) -> ApiResult<Vec<Value>> {
    let ids: Vec<Uuid> = items.iter().map(|i| i.id).collect();
    let mut passkeys: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for p in vault::passkeys_of(&st.db, &ids).await? {
        passkeys.entry(p.item_id).or_default().push(p.json());
    }
    let grants: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT g.item_id, a.id, a.name FROM agent_vault_items g JOIN agents a ON a.id = g.agent_id
         WHERE g.item_id = ANY($1) ORDER BY a.name",
    )
    .bind(&ids)
    .fetch_all(&st.db)
    .await?;
    let mut agents: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for (item, id, name) in grants {
        agents.entry(item).or_default().push(json!({ "id": id, "name": name }));
    }
    let names: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM teams WHERE org_id = $1")
            .bind(acc.org_id)
            .fetch_all(&st.db)
            .await?
            .into_iter()
            .collect();
    let makers: Vec<Uuid> = items.iter().filter_map(|i| i.created_by).collect();
    let people: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM users WHERE id = ANY($1)")
            .bind(&makers)
            .fetch_all(&st.db)
            .await?
            .into_iter()
            .collect();
    let bots: Vec<Uuid> = items.iter().filter_map(|i| i.created_by_agent).collect();
    let bot_names: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM agents WHERE id = ANY($1)")
            .bind(&bots)
            .fetch_all(&st.db)
            .await?
            .into_iter()
            .collect();
    Ok(items
        .iter()
        .map(|it| {
            json!({
                "id": it.id, "kind": it.kind, "name": it.name, "username": it.username, "sites": it.sites,
                "env_name": (it.kind == "api_key").then(|| it.env()),
                "has_secret": it.has_secret, "has_totp": it.has_totp, "notes": it.notes,
                "scope": it.scope(), "team_id": it.team_id,
                "team_name": it.team_id.and_then(|t| names.get(&t).cloned()),
                "created_by": it.created_by.and_then(|u| people.get(&u).cloned()),
                "created_by_agent": it.created_by_agent.map(|a| json!({ "id": a, "name": bot_names.get(&a) })),
                "created_at": it.created_at, "updated_at": it.updated_at, "last_used_at": it.last_used_at,
                "can_manage": vault::can_manage(acc, it),
                "passkeys": passkeys.remove(&it.id).unwrap_or_default(),
                "agents": agents.remove(&it.id).unwrap_or_default(),
            })
        })
        .collect())
}

/// `GET /api/orgs/{org}/vault`: the items the caller may see.
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    vault::require_unlocked(&st, &actor).await?;
    let items: Vec<Item> =
        sqlx::query_as(&format!("SELECT {ITEM_COLS} FROM vault_items i WHERE i.org_id = $1 ORDER BY lower(i.name)"))
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    let items: Vec<Item> = items.into_iter().filter(|i| vault::can_see(&acc, i)).collect();
    Ok(Json(json!(items_json(&st, &acc, &items).await?)))
}

/// `GET /api/vault/{id}`
pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (it, acc) = load(&st, &actor, id).await?;
    let mut v = items_json(&st, &acc, std::slice::from_ref(&it)).await?;
    Ok(Json(v.remove(0)))
}

#[derive(Deserialize, Default)]
pub struct ItemBody {
    pub kind: Option<String>,
    pub name: Option<String>,
    /// personal (the default), team or org.
    pub scope: Option<String>,
    pub team_id: Option<Uuid>,
    pub username: Option<String>,
    /// The password or API key; empty clears it, left out keeps it.
    pub secret: Option<String>,
    /// An otpauth:// URI or a setup key; empty clears it, left out keeps it.
    pub totp: Option<String>,
    pub sites: Option<Vec<String>>,
    pub env_name: Option<String>,
    pub notes: Option<String>,
    /// Agents to give the new item to.
    pub agents: Option<Vec<Uuid>>,
}

/// Where an item lives: (team_id, owner_id), checked against what the caller may create.
fn placement(acc: &Access, scope: &str, team: Option<Uuid>) -> ApiResult<(Option<Uuid>, Option<Uuid>)> {
    match scope {
        "personal" => Ok((None, Some(acc.user_id))),
        "team" => {
            let t = team.ok_or_else(|| bad("choose the team the item belongs to"))?;
            acc.require_create(Res::Vault, Some(t))?;
            Ok((Some(t), None))
        }
        "org" => {
            acc.require_create(Res::Vault, None)?;
            Ok((None, None))
        }
        _ => Err(bad("scope must be personal, team or org")),
    }
}

fn clean_name(s: &str) -> ApiResult<String> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 100 {
        return Err(bad("the name must be 1 to 100 characters"));
    }
    Ok(s.to_string())
}

fn clean_secret(s: &str) -> ApiResult<Option<String>> {
    if s.len() > vault::MAX_SECRET {
        return Err(bad("the secret is too long"));
    }
    Ok((!s.is_empty()).then(|| s.to_string()))
}

fn sealed_totp(st: &AppState, s: &str) -> ApiResult<Option<Vec<u8>>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let t = Totp::parse(s).map_err(bad)?;
    Ok(Some(st.crypto.seal(&serde_json::to_vec(&t).map_err(|e| AppError::Internal(e.into()))?)))
}

fn clean_env(kind: &str, env: Option<&str>) -> ApiResult<Option<String>> {
    match env.map(str::trim).filter(|e| !e.is_empty()) {
        Some(_) if kind != "api_key" => Ok(None),
        Some(e) if vault::valid_env_name(e) => Ok(Some(e.to_string())),
        Some(e) => Err(bad(format!("{e:?} is not an environment variable name (A-Z, 0-9 and _)"))),
        None => Ok(None),
    }
}

/// `POST /api/orgs/{org}/vault`
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<ItemBody>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    vault::require_unlocked(&st, &actor).await?;
    let id = insert(&st, &actor, &acc, org, &b).await?;
    if let Some(agents) = &b.agents {
        let it = vault::fetch(&st.db, id).await?.ok_or_else(not_found)?;
        set_grants(&st, &actor, &acc, &it, agents).await?;
    }
    get(State(st), actor, Path(id)).await
}

/// Saves a new item where the caller may put it, and records it in the audit log.
pub(crate) async fn insert(st: &AppState, actor: &Actor, acc: &Access, org: Uuid, b: &ItemBody) -> ApiResult<Uuid> {
    let kind = b.kind.as_deref().unwrap_or("login");
    if !vault::KINDS.contains(&kind) {
        return Err(bad("kind must be login or api_key"));
    }
    let name = clean_name(b.name.as_deref().unwrap_or(""))?;
    let (team, owner) = placement(acc, b.scope.as_deref().unwrap_or("personal"), b.team_id)?;
    let secret = clean_secret(b.secret.as_deref().unwrap_or(""))?;
    if kind == "api_key" && secret.is_none() {
        return Err(bad("enter the API key"));
    }
    let sites = vault::normalize_sites(b.sites.as_deref().unwrap_or_default()).map_err(bad)?;
    let totp = if kind == "login" { sealed_totp(st, b.totp.as_deref().unwrap_or(""))? } else { None };
    let env = clean_env(kind, b.env_name.as_deref())?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO vault_items (id, org_id, team_id, owner_id, kind, name, username, sites, env_name, secret_enc, totp_enc, notes, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
    )
    .bind(id)
    .bind(org)
    .bind(team)
    .bind(owner)
    .bind(kind)
    .bind(&name)
    .bind(b.username.as_deref().map(str::trim).filter(|u| !u.is_empty()))
    .bind(&sites)
    .bind(env)
    .bind(secret.map(|s| st.crypto.seal(s.as_bytes())))
    .bind(totp)
    .bind(b.notes.as_deref().unwrap_or("").trim())
    .bind(actor.user_id)
    .execute(&st.db)
    .await
    .map_err(conflict)?;
    audit::record(&st.db, Some(org), By::User(actor), "vault.create", &name).await;
    Ok(id)
}

/// `PATCH /api/vault/{id}`: what the body leaves out stays as it is.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ItemBody>,
) -> ApiResult<Json<Value>> {
    let (it, acc) = load_managed(&st, &actor, id).await?;
    let name = b.name.as_deref().map(clean_name).transpose()?;
    // Only moving an item needs the right to put one where it goes.
    let place = b
        .scope
        .as_deref()
        .filter(|s| *s != it.scope() || (*s == "team" && b.team_id != it.team_id))
        .map(|s| placement(&acc, s, b.team_id))
        .transpose()?;
    let secret = b.secret.as_deref().map(clean_secret).transpose()?;
    if it.kind == "api_key" && matches!(secret, Some(None)) {
        return Err(bad("an API key item needs its key"));
    }
    let sites = b.sites.as_deref().map(vault::normalize_sites).transpose().map_err(bad)?;
    let totp = match (&b.totp, it.kind.as_str()) {
        (Some(t), "login") => Some(sealed_totp(&st, t)?),
        _ => None,
    };
    let env = b.env_name.as_deref().map(|e| clean_env(&it.kind, Some(e))).transpose()?;
    sqlx::query(
        "UPDATE vault_items SET name = COALESCE($2, name),
             team_id = CASE WHEN $3 THEN $4 ELSE team_id END, owner_id = CASE WHEN $3 THEN $5 ELSE owner_id END,
             username = CASE WHEN $6 THEN NULLIF($7, '') ELSE username END,
             secret_enc = CASE WHEN $8 THEN $9 ELSE secret_enc END,
             totp_enc = CASE WHEN $10 THEN $11 ELSE totp_enc END,
             sites = COALESCE($12, sites),
             env_name = CASE WHEN $13 THEN $14 ELSE env_name END,
             notes = COALESCE($15, notes), updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(place.is_some())
    .bind(place.and_then(|p| p.0))
    .bind(place.and_then(|p| p.1))
    .bind(b.username.is_some())
    .bind(b.username.as_deref().map(str::trim))
    .bind(secret.is_some())
    .bind(secret.flatten().map(|s| st.crypto.seal(s.as_bytes())))
    .bind(totp.is_some())
    .bind(totp.flatten())
    .bind(sites)
    .bind(env.is_some())
    .bind(env.flatten())
    .bind(b.notes.as_deref().map(str::trim))
    .execute(&st.db)
    .await
    .map_err(conflict)?;
    // Moved where some of its agents' managers no longer see it: they keep the grant,
    // as they keep any other; the people who manage the item decide.
    audit::record(&st.db, Some(it.org_id), By::User(&actor), "vault.update", &it.name).await;
    get(State(st), actor, Path(id)).await
}

/// `DELETE /api/vault/{id}`: its passkeys go with it.
pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (it, _) = load_managed(&st, &actor, id).await?;
    sqlx::query("DELETE FROM vault_items WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(it.org_id), By::User(&actor), "vault.delete", &it.name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
pub struct RevealBody {
    /// secret (the default) or totp.
    field: Option<String>,
}

/// `POST /api/vault/{id}/reveal`: the password or API key, or the current one-time
/// code. Each reveal goes to the audit log.
pub async fn reveal(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    body: Option<Json<RevealBody>>,
) -> ApiResult<Json<Value>> {
    let (it, _) = load_managed(&st, &actor, id).await?;
    let field = body.and_then(|b| b.0.field).unwrap_or_else(|| "secret".into());
    let (secret_enc, totp_enc): (Option<Vec<u8>>, Option<Vec<u8>>) =
        sqlx::query_as("SELECT secret_enc, totp_enc FROM vault_items WHERE id = $1").bind(id).fetch_one(&st.db).await?;
    let out = match field.as_str() {
        "secret" => {
            let s = secret_enc.ok_or_else(|| bad("this item has no password or key"))?;
            audit::record(&st.db, Some(it.org_id), By::User(&actor), "vault.reveal", &it.name).await;
            json!({ "secret": st.crypto.open_string(&s)? })
        }
        "totp" => {
            let s = totp_enc.ok_or_else(|| bad("this item has no one-time code"))?;
            let t: Totp = serde_json::from_slice(&st.crypto.open(&s)?).map_err(|e| AppError::Internal(e.into()))?;
            let (code, left) = t.now();
            audit::record(&st.db, Some(it.org_id), By::User(&actor), "vault.totp", &it.name).await;
            json!({ "code": code, "expires_in": left, "period": t.period })
        }
        _ => return Err(bad("field must be secret or totp")),
    };
    let _ = sqlx::query("UPDATE vault_items SET last_used_at = now() WHERE id = $1").bind(id).execute(&st.db).await;
    Ok(Json(out))
}

/// Gives an item to exactly these agents. Adding one needs managing that agent;
/// taking one away needs only managing the item.
async fn set_grants(st: &AppState, actor: &Actor, acc: &Access, it: &Item, want: &[Uuid]) -> ApiResult<()> {
    let have: Vec<Uuid> = sqlx::query_scalar("SELECT agent_id FROM agent_vault_items WHERE item_id = $1")
        .bind(it.id)
        .fetch_all(&st.db)
        .await?;
    for a in want.iter().filter(|a| !have.contains(a)) {
        let row: Option<(Uuid, Option<Uuid>, Option<Uuid>, String)> =
            sqlx::query_as("SELECT org_id, team_id, created_by, name FROM agents WHERE id = $1")
                .bind(a)
                .fetch_optional(&st.db)
                .await?;
        let (org, team, by, name) = row.ok_or_else(|| AppError::NotFound("agent".into()))?;
        if org != it.org_id || !acc.can_manage(Res::Agents, team, by) {
            return Err(AppError::Forbidden(format!("you cannot give vault items to {name}")));
        }
        sqlx::query(
            "INSERT INTO agent_vault_items (agent_id, item_id, granted_by) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(a)
        .bind(it.id)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
        audit::record(&st.db, Some(it.org_id), By::User(actor), "vault.grant", &format!("{} → {name}", it.name)).await;
    }
    let gone: Vec<Uuid> = have.into_iter().filter(|a| !want.contains(a)).collect();
    if !gone.is_empty() {
        sqlx::query("DELETE FROM agent_vault_items WHERE item_id = $1 AND agent_id = ANY($2)")
            .bind(it.id)
            .bind(&gone)
            .execute(&st.db)
            .await?;
        audit::record(&st.db, Some(it.org_id), By::User(actor), "vault.revoke", &it.name).await;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct GrantsBody {
    agents: Vec<Uuid>,
}

/// `PUT /api/vault/{id}/agents`
pub async fn put_agents(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<GrantsBody>,
) -> ApiResult<Json<Value>> {
    let (it, acc) = load_managed(&st, &actor, id).await?;
    set_grants(&st, &actor, &acc, &it, &b.agents).await?;
    get(State(st), actor, Path(id)).await
}

/// `GET /api/agents/{id}/vault`: what the agent may use. Items the caller cannot see
/// (someone's personal login) show only their name and kind.
pub async fn agent_items(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (agent, acc) = super::agents::load(&st, &actor, id).await?;
    vault::require_unlocked(&st, &actor).await?;
    let items: Vec<Item> = sqlx::query_as(&format!(
        "SELECT {ITEM_COLS} FROM vault_items i JOIN agent_vault_items g ON g.item_id = i.id
         WHERE g.agent_id = $1 ORDER BY lower(i.name)"
    ))
    .bind(agent.id)
    .fetch_all(&st.db)
    .await?;
    let (seen, hidden): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| vault::can_see(&acc, i));
    let mut out = items_json(&st, &acc, &seen).await?;
    out.extend(hidden.iter().map(|i| {
        json!({ "id": i.id, "kind": i.kind, "name": i.name, "scope": i.scope(), "hidden": true, "can_manage": false })
    }));
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
pub struct AgentItemsBody {
    items: Vec<Uuid>,
}

/// `PUT /api/agents/{id}/vault`: the items the agent may use. Adding one needs
/// managing it; taking one away needs only managing the agent.
pub async fn put_agent_items(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<AgentItemsBody>,
) -> ApiResult<Json<Value>> {
    let (agent, acc) = super::agents::load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, agent.team_id, agent.created_by)?;
    vault::require_unlocked(&st, &actor).await?;
    let have: Vec<Uuid> = sqlx::query_scalar("SELECT item_id FROM agent_vault_items WHERE agent_id = $1")
        .bind(id)
        .fetch_all(&st.db)
        .await?;
    for item in b.items.iter().filter(|i| !have.contains(i)) {
        let it = vault::fetch(&st.db, *item).await?.ok_or_else(not_found)?;
        if it.org_id != agent.org_id || !vault::can_manage(&acc, &it) {
            return Err(AppError::Forbidden(format!("you cannot give {} to agents", it.name)));
        }
        sqlx::query(
            "INSERT INTO agent_vault_items (agent_id, item_id, granted_by) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(it.id)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
        audit::record(
            &st.db,
            Some(agent.org_id),
            By::User(&actor),
            "vault.grant",
            &format!("{} → {}", it.name, agent.name),
        )
        .await;
    }
    let gone: Vec<Uuid> = have.into_iter().filter(|i| !b.items.contains(i)).collect();
    if !gone.is_empty() {
        sqlx::query("DELETE FROM agent_vault_items WHERE agent_id = $1 AND item_id = ANY($2)")
            .bind(id)
            .bind(&gone)
            .execute(&st.db)
            .await?;
        audit::record(&st.db, Some(agent.org_id), By::User(&actor), "vault.revoke", &agent.name).await;
    }
    agent_items(State(st), actor, Path(id)).await
}

/// `DELETE /api/vault/{id}/passkeys/{pid}`: sites that knew it can no longer be signed in to with it.
pub async fn delete_passkey(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, pid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (it, _) = load_managed(&st, &actor, id).await?;
    let gone = sqlx::query("DELETE FROM vault_passkeys WHERE id = $1 AND item_id = $2")
        .bind(pid)
        .bind(id)
        .execute(&st.db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound("passkey".into()));
    }
    audit::record(&st.db, Some(it.org_id), By::User(&actor), "vault.passkey.delete", &it.name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct RegisterBody {
    rp_id: String,
    #[serde(default)]
    user_name: String,
    #[serde(default)]
    display_name: String,
    /// The site's id for the account (base64url).
    user_handle: String,
    /// SHA-256 of the client data the platform made (base64url).
    client_data_hash: String,
    /// A login to add the passkey to; without it a new login is made.
    item_id: Option<Uuid>,
    /// Where a new login goes: personal (the default), team or org.
    scope: Option<String>,
    team_id: Option<Uuid>,
    /// Credentials the site already has for this account (base64url).
    #[serde(default)]
    exclude: Vec<String>,
}

fn hash_arg(s: &str) -> ApiResult<Vec<u8>> {
    let h = from_b64url(s).map_err(|_| bad("client_data_hash must be base64url"))?;
    if h.len() != 32 {
        return Err(bad("client_data_hash must be a SHA-256 hash"));
    }
    Ok(h)
}

/// `POST /api/orgs/{org}/vault/passkeys`: makes a passkey, for a platform that asks
/// the vault to be its authenticator (the iOS app's AutoFill). The platform has
/// checked that the page or app may use `rp_id`.
pub async fn register_passkey(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<RegisterBody>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    vault::require_unlocked(&st, &actor).await?;
    let rp = gx_proto::vm::normalize_site(&b.rp_id).ok_or_else(|| bad("rp_id is not a host name"))?;
    let handle = from_b64url(&b.user_handle).map_err(|_| bad("user_handle must be base64url"))?;
    if handle.is_empty() || handle.len() > 64 {
        return Err(bad("user_handle must be 1 to 64 bytes"));
    }
    hash_arg(&b.client_data_hash)?;
    let excluded: Vec<Vec<u8>> = b.exclude.iter().filter_map(|e| from_b64url(e).ok()).collect();
    let known: Option<String> = sqlx::query_scalar(
        "SELECT i.name FROM vault_passkeys p JOIN vault_items i ON i.id = p.item_id
         WHERE i.org_id = $1 AND p.credential_id = ANY($2)",
    )
    .bind(org)
    .bind(&excluded)
    .fetch_optional(&st.db)
    .await?;
    if let Some(name) = known {
        return Err(AppError::Conflict(format!("this account already has a passkey in the vault ({name})")));
    }
    let item = match b.item_id {
        Some(id) => {
            let (it, _) = load_managed(&st, &actor, id).await?;
            if it.org_id != org || it.kind != "login" {
                return Err(bad("passkeys belong to logins"));
            }
            it
        }
        None => {
            let (team, owner) = placement(&acc, b.scope.as_deref().unwrap_or("personal"), b.team_id)?;
            let name = vault::free_name(&st.db, org, owner, &rp).await?;
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO vault_items (id, org_id, team_id, owner_id, kind, name, username, sites, created_by)
                 VALUES ($1,$2,$3,$4,'login',$5,$6,$7,$8)",
            )
            .bind(id)
            .bind(org)
            .bind(team)
            .bind(owner)
            .bind(&name)
            .bind(Some(b.user_name.trim()).filter(|u| !u.is_empty()))
            .bind(vec![rp.clone()])
            .bind(actor.user_id)
            .execute(&st.db)
            .await
            .map_err(conflict)?;
            vault::fetch(&st.db, id).await?.ok_or_else(not_found)?
        }
    };
    let (p, reg) = vault::add_passkey(&st, item.id, &rp, &handle, b.user_name.trim(), b.display_name.trim()).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "vault.passkey.create", &format!("{} · {rp}", item.name)).await;
    Ok(Json(json!({
        "item_id": item.id, "passkey_id": p.id, "rp_id": rp, "credential_id": vault::b64(&p.credential_id),
        "attestation_object": vault::b64(&reg.attestation_object), "authenticator_data": vault::b64(&reg.auth_data),
    })))
}

#[derive(Deserialize)]
pub struct AssertBody {
    client_data_hash: String,
    /// The relying party the platform asks for; it must be the passkey's.
    rp_id: Option<String>,
}

/// `POST /api/vault-passkeys/{pid}/assert`: signs a sign-in with a passkey, for the
/// iOS app's AutoFill.
pub async fn assert_passkey(
    State(st): State<AppState>,
    actor: Actor,
    Path(pid): Path<Uuid>,
    Json(b): Json<AssertBody>,
) -> ApiResult<Json<Value>> {
    vault::require_unlocked(&st, &actor).await?;
    let (item, rp_id): (Uuid, String) = sqlx::query_as("SELECT item_id, rp_id FROM vault_passkeys WHERE id = $1")
        .bind(pid)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("passkey".into()))?;
    let (it, _) = load_managed(&st, &actor, item).await?;
    if let Some(rp) = b.rp_id.as_deref().filter(|rp| !rp.eq_ignore_ascii_case(&rp_id)) {
        return Err(bad(format!("this passkey belongs to {rp_id}, not {rp}")));
    }
    let hash = hash_arg(&b.client_data_hash)?;
    let (p, auth, sig) = vault::sign(&st, pid, &hash).await.map_err(bad)?;
    audit::record(
        &st.db,
        Some(it.org_id),
        By::User(&actor),
        "vault.passkey.use",
        &format!("{} · {}", it.name, p.rp_id),
    )
    .await;
    Ok(Json(json!({
        "credential_id": vault::b64(&p.credential_id), "user_handle": vault::b64(&p.user_handle), "rp_id": p.rp_id,
        "user_name": p.user_name, "authenticator_data": vault::b64(&auth), "signature": vault::b64(&sig),
    })))
}
