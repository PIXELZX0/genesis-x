use crate::{
    api::vms::{create_vm, CreateVm},
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::{org_access, Access, Res},
    runtime::{
        self,
        harness::Harness,
        tools::{AgentRow, Perms, AGENT_COLS, TOOL_GROUPS},
    },
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// The characters an agent can appear as. The apps have a picture of each (design/characters).
pub const CHARACTERS: &[&str] = &["exi", "nova", "puff", "dew", "tofu", "mochi", "boo", "bean"];

/// The character the fewest of the organization's agents use, the first of them on a tie.
async fn next_character(st: &AppState, org: Uuid) -> ApiResult<&'static str> {
    let used: Vec<(String, i64)> =
        sqlx::query_as("SELECT character, COUNT(*) FROM agents WHERE org_id = $1 GROUP BY character")
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    Ok(least_used(&used))
}

fn least_used(used: &[(String, i64)]) -> &'static str {
    let count = |c: &str| used.iter().find(|(u, _)| u == c).map_or(0, |(_, n)| *n);
    CHARACTERS.iter().copied().min_by_key(|c| count(c)).unwrap_or(CHARACTERS[0])
}

fn is_color(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

async fn agent_json(st: &AppState, a: &AgentRow) -> ApiResult<Value> {
    let vms: Vec<(Uuid, String, String, bool, Option<String>)> = sqlx::query_as(
        "SELECT v.id, v.name, v.status, av.is_default, n.name FROM agent_vms av JOIN vms v ON v.id = av.vm_id
         LEFT JOIN nodes n ON n.id = v.node_id WHERE av.agent_id = $1 ORDER BY av.is_default DESC, v.name",
    )
    .bind(a.id)
    .fetch_all(&st.db)
    .await?;
    let cred: Option<(String, String)> = match a.credential_id {
        Some(c) => {
            sqlx::query_as("SELECT name, kind FROM provider_credentials WHERE id = $1")
                .bind(c)
                .fetch_optional(&st.db)
                .await?
        }
        None => None,
    };
    let last: Option<(chrono::DateTime<chrono::Utc>,)> =
        sqlx::query_as("SELECT MAX(updated_at) FROM sessions WHERE agent_id = $1 HAVING COUNT(*) > 0")
            .bind(a.id)
            .fetch_optional(&st.db)
            .await?;
    let running: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM sessions WHERE agent_id = $1 AND status IN ('running','queued')")
            .bind(a.id)
            .fetch_one(&st.db)
            .await?;
    let mut v = serde_json::to_value(a).map_err(anyhow::Error::from)?;
    v["permissions"] = json!(a.perms());
    let h = a.harness();
    v["harness"] = json!(h);
    let lim = runtime::limits::known(st, a.credential_id, &a.model, &runtime::harness::Harness::default()).await;
    v["harness_defaults"] = json!({
        "context_window": lim.context_window,
        "context_window_source": lim.source.as_str(),
        "max_output": lim.max_output,
        "compact_at": runtime::harness::DEFAULT_COMPACT_AT,
        "max_turns": runtime::harness::DEFAULT_MAX_TURNS,
    });
    let today: Option<(i64, i64)> = sqlx::query_as(
        "SELECT input_tokens, output_tokens FROM agent_usage_daily WHERE agent_id = $1 AND day = (now() AT TIME ZONE 'UTC')::date",
    )
    .bind(a.id)
    .fetch_optional(&st.db)
    .await?;
    let (i, o) = today.unwrap_or_default();
    v["usage_today"] = json!({ "input_tokens": i, "output_tokens": o });
    let (wi, wr, ww): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(input_tokens), 0)::int8, COALESCE(SUM(cache_read_tokens), 0)::int8, COALESCE(SUM(cache_write_tokens), 0)::int8
         FROM agent_usage_daily WHERE agent_id = $1 AND day > (now() AT TIME ZONE 'UTC')::date - 7",
    )
    .bind(a.id)
    .fetch_one(&st.db)
    .await?;
    v["usage_week"] = json!({ "input_tokens": wi, "cache_read_tokens": wr, "cache_write_tokens": ww });
    v["vms"] = json!(vms.into_iter().map(|(id, name, status, d, node)| json!({ "id": id, "name": name, "status": status, "is_default": d, "node": node })).collect::<Vec<_>>());
    v["provider"] = json!(cred.map(|(n, k)| json!({ "name": n, "kind": k })));
    let mail: Option<(String, String)> = match a.mail_server_id {
        Some(m) => {
            sqlx::query_as("SELECT name, from_address FROM mail_servers WHERE id = $1")
                .bind(m)
                .fetch_optional(&st.db)
                .await?
        }
        None => None,
    };
    v["mail_server"] = json!(mail.map(|(n, f)| json!({ "name": n, "from_address": f })));
    v["access"] = if a.restricted { access_json(st, a.id).await? } else { Value::Null };
    v["last_active"] = json!(last.map(|l| l.0));
    v["status"] = json!(if running.0 > 0 { "running" } else { "idle" });
    Ok(v)
}

pub async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(AgentRow, Access)> {
    let a: AgentRow = sqlx::query_as(&format!("SELECT {AGENT_COLS} FROM agents WHERE id = $1"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("agent".into()))?;
    let acc = org_access(&st.db, actor, a.org_id).await?;
    if !acc.can_use(a.id, a.team_id, a.created_by) {
        return Err(crate::error::forbidden());
    }
    Ok((a, acc))
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let mut rows: Vec<AgentRow> =
        sqlx::query_as(&format!("SELECT {AGENT_COLS} FROM agents WHERE org_id = $1 ORDER BY name"))
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    rows.retain(|a| acc.can_use(a.id, a.team_id, a.created_by));
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let mut v = agent_json(&st, r).await?;
        v["can_manage"] = json!(acc.can_manage(Res::Agents, r.team_id, r.created_by));
        out.push(v);
    }
    Ok(Json(json!(out)))
}

#[derive(Deserialize, Default)]
pub struct AgentBody {
    name: Option<String>,
    description: Option<String>,
    system_prompt: Option<String>,
    #[serde(default, deserialize_with = "double")]
    team_id: Option<Option<Uuid>>,
    credential_id: Option<Uuid>,
    model: Option<String>,
    #[serde(default, deserialize_with = "double")]
    effort: Option<Option<String>>,
    tools: Option<Vec<String>>,
    permissions: Option<Perms>,
    /// Who may use it: null for its team (or everyone, without one).
    #[serde(default, deserialize_with = "double")]
    access: Option<Option<AccessBody>>,
    harness: Option<Harness>,
    /// The organization mail server the `email` tool group sends through; null clears it.
    #[serde(default, deserialize_with = "double")]
    mail_server_id: Option<Option<Uuid>>,
    /// One of [`CHARACTERS`]; a new agent without one gets the least used.
    character: Option<String>,
    /// The character's colour, `#rrggbb`; null is its own.
    #[serde(default, deserialize_with = "double")]
    character_color: Option<Option<String>>,
    /// On create: VMs to attach (the first is the default) …
    vm_ids: Option<Vec<Uuid>>,
    /// … or a new VM to create for the agent.
    new_vm: Option<CreateVmBody>,
}

/// Distinguish a missing field (None) from an explicit null (Some(None)).
pub(crate) fn double<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

#[derive(Deserialize)]
pub struct CreateVmBody {
    name: String,
    image: Option<String>,
    cpus: Option<f32>,
    memory_mb: Option<i32>,
}

fn validate(b: &AgentBody) -> ApiResult<()> {
    if let Some(n) = &b.name {
        if n.trim().is_empty() || n.len() > 64 {
            return Err(bad("name must be 1–64 characters"));
        }
    }
    if let Some(Some(e)) = &b.effort {
        if !EFFORTS.contains(&e.as_str()) {
            return Err(bad("effort must be low, medium, high, xhigh or max"));
        }
    }
    if let Some(c) = &b.character {
        if !CHARACTERS.contains(&c.as_str()) {
            return Err(bad(format!("character must be one of {}", CHARACTERS.join(", "))));
        }
    }
    if let Some(Some(c)) = &b.character_color {
        if !is_color(c) {
            return Err(bad("character_color must look like #1a2b3c, or be null for the character's own colour"));
        }
    }
    if let Some(h) = &b.harness {
        h.validate().map_err(bad)?;
    }
    if let Some(t) = &b.tools {
        if let Some(bad_t) = t.iter().find(|t| !TOOL_GROUPS.contains(&t.as_str())) {
            return Err(bad(format!("unknown tool group {bad_t}")));
        }
    }
    Ok(())
}

/// Fallback providers must belong to the agent's organization.
async fn check_fallbacks(st: &AppState, org: Uuid, h: &Option<Harness>) -> ApiResult<()> {
    for f in h.iter().flat_map(|h| &h.fallbacks) {
        check_credential(st, org, f.credential_id).await?;
    }
    Ok(())
}

/// The people and roles that may use a restricted agent. Whoever manages it can as well.
#[derive(Deserialize, Default)]
pub struct AccessBody {
    #[serde(default)]
    user_ids: Vec<Uuid>,
    #[serde(default)]
    role_ids: Vec<Uuid>,
}

async fn access_json(st: &AppState, agent: Uuid) -> ApiResult<Value> {
    let named = |rows: Vec<(Uuid, String)>| {
        json!(rows.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>())
    };
    let users = sqlx::query_as(
        "SELECT u.id, u.name FROM agent_access x JOIN users u ON u.id = x.user_id WHERE x.agent_id = $1 ORDER BY u.name",
    );
    let roles = sqlx::query_as(
        "SELECT r.id, r.name FROM agent_access x JOIN org_roles r ON r.id = x.role_id WHERE x.agent_id = $1 ORDER BY lower(r.name)",
    );
    Ok(json!({
        "users": named(users.bind(agent).fetch_all(&st.db).await?),
        "roles": named(roles.bind(agent).fetch_all(&st.db).await?),
    }))
}

async fn check_access(st: &AppState, org: Uuid, want: &Option<Option<AccessBody>>) -> ApiResult<()> {
    let Some(Some(w)) = want else { return Ok(()) };
    let known: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT unnest($2::uuid[]) EXCEPT SELECT user_id FROM org_members WHERE org_id = $1)
            AND NOT EXISTS (SELECT unnest($3::uuid[]) EXCEPT SELECT id FROM org_roles WHERE org_id = $1)",
    )
    .bind(org)
    .bind(&w.user_ids)
    .bind(&w.role_ids)
    .fetch_one(&st.db)
    .await?;
    if known {
        Ok(())
    } else {
        Err(bad("only members and roles of the organization can be allowed to use an agent"))
    }
}

/// What the audit log says of who may use an agent.
async fn access_line(st: &AppState, agent: Uuid, access: &Option<AccessBody>) -> ApiResult<String> {
    let name: String =
        sqlx::query_scalar("SELECT name FROM agents WHERE id = $1").bind(agent).fetch_one(&st.db).await?;
    if access.is_none() {
        return Ok(format!("{name} · its team"));
    }
    let v = access_json(st, agent).await?;
    let on = ["roles", "users"].iter().flat_map(|k| v[k].as_array().into_iter().flatten());
    let on: Vec<&str> = on.filter_map(|x| x["name"].as_str()).collect();
    Ok(format!("{name} · {}", if on.is_empty() { "only who manages it".into() } else { on.join(", ") }))
}

async fn set_access(tx: &mut sqlx::PgConnection, org: Uuid, agent: Uuid, want: &Option<AccessBody>) -> ApiResult<()> {
    sqlx::query("UPDATE agents SET restricted = $2 WHERE id = $1")
        .bind(agent)
        .bind(want.is_some())
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM agent_access WHERE agent_id = $1").bind(agent).execute(&mut *tx).await?;
    if let Some(w) = want {
        sqlx::query(
            "INSERT INTO agent_access (agent_id, org_id, user_id, role_id)
             SELECT DISTINCT $1::uuid, $2::uuid, u, NULL::uuid FROM unnest($3::uuid[]) u
             UNION ALL SELECT DISTINCT $1::uuid, $2::uuid, NULL::uuid, r FROM unnest($4::uuid[]) r",
        )
        .bind(agent)
        .bind(org)
        .bind(&w.user_ids)
        .bind(&w.role_ids)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Agents to delegate or write to must be in the organization and visible to the person.
async fn check_delegates(st: &AppState, acc: &Access, org: Uuid, h: &Option<Harness>) -> ApiResult<()> {
    let delegates = h.iter().filter_map(|h| h.delegation.as_ref()).flat_map(|d| &d.agents);
    let peers = h.iter().filter_map(|h| h.messaging.as_ref()).flat_map(|m| &m.agents);
    for id in delegates.chain(peers) {
        let agent: Option<(Option<Uuid>, Option<Uuid>)> =
            sqlx::query_as("SELECT team_id, created_by FROM agents WHERE id = $1 AND org_id = $2")
                .bind(id)
                .bind(org)
                .fetch_optional(&st.db)
                .await?;
        match agent {
            Some((t, by)) if acc.can_use(*id, t, by) => {}
            _ => return Err(bad("unknown agent to delegate or write to")),
        }
    }
    Ok(())
}

async fn check_mail_server(st: &AppState, org: Uuid, id: Option<Option<Uuid>>) -> ApiResult<()> {
    let Some(Some(id)) = id else { return Ok(()) };
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mail_servers WHERE id = $1 AND org_id = $2)")
        .bind(id)
        .bind(org)
        .fetch_one(&st.db)
        .await?;
    if ok {
        Ok(())
    } else {
        Err(bad("unknown mail server"))
    }
}

async fn check_credential(st: &AppState, org: Uuid, cred: Uuid) -> ApiResult<()> {
    let kind: Option<(String, String)> =
        sqlx::query_as("SELECT name, kind FROM provider_credentials WHERE id = $1 AND org_id = $2")
            .bind(cred)
            .bind(org)
            .fetch_optional(&st.db)
            .await?;
    match kind {
        None => Err(bad("unknown provider")),
        // Voyage AI and ElevenLabs only embed or transcribe.
        Some((name, kind)) if gx_llm::ProviderKind::parse(&kind).is_some_and(|k| !k.chats()) => {
            Err(bad(format!("{name} cannot run agents: it is for embeddings or speech to text")))
        }
        Some(_) => Ok(()),
    }
}

/// An agent makes computers and vault items on its own once allowed to, so only someone
/// who may make them where the agent is can allow it.
fn check_permissions(acc: &Access, team: Option<Uuid>, had: &Perms, want: &Option<Perms>) -> ApiResult<()> {
    let Some(want) = want else { return Ok(()) };
    let refuse = |what: &str| Err(AppError::Forbidden(format!("your role does not let you allow an agent to {what}")));
    if want.vm_create && !had.vm_create && !acc.can_create(Res::Computers, team) {
        return refuse("create computers");
    }
    if want.vault_save && !had.vault_save && !acc.can_create(Res::Vault, team) {
        return refuse("save to the vault");
    }
    Ok(())
}

/// Computers an agent may be attached to: same org, visible to the user, and in the agent's team
/// (or org-wide).
async fn check_vms(st: &AppState, acc: &Access, team: Option<Uuid>, ids: &[Uuid]) -> ApiResult<()> {
    let rows: Vec<(Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT id, team_id FROM vms WHERE id = ANY($1) AND org_id = $2")
            .bind(ids)
            .bind(acc.org_id)
            .fetch_all(&st.db)
            .await?;
    if rows.len() != ids.len() {
        return Err(bad("unknown computer"));
    }
    for (_, vt) in rows {
        if !acc.can_view(Res::Computers, vt) || (vt.is_some() && vt != team) {
            return Err(bad("a computer from another team cannot be attached to this agent"));
        }
    }
    Ok(())
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<AgentBody>,
) -> ApiResult<Json<Value>> {
    validate(&b)?;
    let acc = org_access(&st.db, &actor, org).await?;
    let team = b.team_id.flatten();
    acc.require_create(Res::Agents, team)?;
    let name = b.name.as_deref().map(str::trim).ok_or_else(|| bad("name is required"))?.to_string();
    let model = b
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| bad("model is required"))?
        .to_string();
    let cred = b.credential_id.ok_or_else(|| bad("choose a provider"))?;
    check_credential(&st, org, cred).await?;
    check_fallbacks(&st, org, &b.harness).await?;
    check_delegates(&st, &acc, org, &b.harness).await?;
    check_mail_server(&st, org, b.mail_server_id).await?;
    check_permissions(&acc, team, &Perms::default(), &b.permissions)?;
    check_access(&st, org, &b.access).await?;
    if let Some(t) = team {
        let q: (Option<i32>, i64) = sqlx::query_as("SELECT t.max_agents, (SELECT COUNT(*) FROM agents WHERE team_id = t.id) FROM teams t WHERE t.id = $1 AND t.org_id = $2")
            .bind(t)
            .bind(org)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| bad("unknown team"))?;
        if let Some(max) = q.0 {
            if q.1 >= max as i64 {
                return Err(AppError::Conflict(format!("team agent quota reached ({}/{max})", q.1)));
            }
        }
    }
    let mut vm_ids = b.vm_ids.clone().unwrap_or_default();
    vm_ids.dedup();
    if vm_ids.is_empty() && b.new_vm.is_none() {
        return Err(bad("an agent needs at least one computer: attach an existing computer or create a new one"));
    }
    check_vms(&st, &acc, team, &vm_ids).await?;
    let mut tools = b.tools.clone().unwrap_or_else(|| vec!["shell".into(), "files".into(), "artifacts".into()]);
    // Buckets shared with every agent reach new agents too.
    if !tools.iter().any(|t| t == "storage") && super::buckets::shared_with_all(&st, org, team).await {
        tools.push("storage".into());
    }
    let character = match &b.character {
        Some(c) => c.as_str(),
        None => next_character(&st, org).await?,
    };
    let id = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO agents (id, org_id, team_id, name, description, system_prompt, credential_id, model, effort, tools, permissions, created_by, mail_server_id, harness, character, character_color)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)",
    )
    .bind(id)
    .bind(org)
    .bind(team)
    .bind(&name)
    .bind(b.description.as_deref().unwrap_or(""))
    .bind(b.system_prompt.as_deref().unwrap_or(""))
    .bind(cred)
    .bind(&model)
    .bind(b.effort.clone().flatten())
    .bind(&tools)
    .bind(json!(b.permissions.unwrap_or_default()))
    .bind(actor.user_id)
    .bind(b.mail_server_id.flatten())
    .bind(json!(b.harness.clone().unwrap_or_else(Harness::for_new_agent)))
    .bind(character)
    .bind(b.character_color.clone().flatten().map(|c| c.to_lowercase()))
    .execute(&mut *tx)
    .await?;
    if let Some(access) = &b.access {
        set_access(&mut tx, org, id, access).await?;
    }
    tx.commit().await?;
    if let Some(nv) = b.new_vm {
        let created = create_vm(
            &st,
            &actor,
            org,
            CreateVm {
                name: nv.name,
                team_id: team,
                image: nv.image,
                cpus: nv.cpus,
                memory_mb: nv.memory_mb,
                node_id: None,
                kind: None,
            },
        )
        .await;
        match created {
            Ok(vm) => vm_ids.insert(0, vm.id),
            Err(e) => {
                sqlx::query("DELETE FROM agents WHERE id = $1").bind(id).execute(&st.db).await?;
                return Err(e);
            }
        }
    }
    for (i, vm) in vm_ids.iter().enumerate() {
        sqlx::query("INSERT INTO agent_vms (agent_id, vm_id, is_default) VALUES ($1,$2,$3)")
            .bind(id)
            .bind(vm)
            .bind(i == 0)
            .execute(&st.db)
            .await?;
    }
    audit::record(&st.db, Some(org), By::User(&actor), "agent.create", &format!("{name} · {model}")).await;
    let (a, _) = load(&st, &actor, id).await?;
    Ok(Json(agent_json(&st, &a).await?))
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    let mut v = agent_json(&st, &a).await?;
    v["can_manage"] = json!(acc.can_manage(Res::Agents, a.team_id, a.created_by));
    Ok(Json(v))
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<AgentBody>,
) -> ApiResult<Json<Value>> {
    validate(&b)?;
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    if let Some(c) = b.credential_id {
        check_credential(&st, a.org_id, c).await?;
    }
    check_fallbacks(&st, a.org_id, &b.harness).await?;
    check_delegates(&st, &acc, a.org_id, &b.harness).await?;
    check_mail_server(&st, a.org_id, b.mail_server_id).await?;
    let team = match b.team_id {
        Some(t) if t != a.team_id => {
            acc.require_create(Res::Agents, t)?;
            Some(t)
        }
        _ => None,
    };
    check_permissions(&acc, team.unwrap_or(a.team_id), &a.perms(), &b.permissions)?;
    check_access(&st, a.org_id, &b.access).await?;
    let mut tx = st.db.begin().await?;
    let effort_set = b.effort.is_some();
    sqlx::query(
        "UPDATE agents SET name = COALESCE($2, name), description = COALESCE($3, description),
            system_prompt = COALESCE($4, system_prompt), credential_id = COALESCE($5, credential_id),
            model = COALESCE($6, model), effort = CASE WHEN $7 THEN $8 ELSE effort END,
            tools = COALESCE($9, tools), permissions = COALESCE($10, permissions),
            team_id = CASE WHEN $11 THEN $12 ELSE team_id END,
            mail_server_id = CASE WHEN $13 THEN $14 ELSE mail_server_id END,
            harness = COALESCE($15, harness), character = COALESCE($16, character),
            character_color = CASE WHEN $17 THEN $18 ELSE character_color END, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(b.name.as_deref().map(str::trim))
    .bind(b.description.as_deref())
    .bind(b.system_prompt.as_deref())
    .bind(b.credential_id)
    .bind(b.model.as_deref().map(str::trim).filter(|m| !m.is_empty()))
    .bind(effort_set)
    .bind(b.effort.flatten())
    .bind(b.tools.as_ref())
    .bind(b.permissions.map(|p| json!(p)))
    .bind(team.is_some())
    .bind(team.flatten())
    .bind(b.mail_server_id.is_some())
    .bind(b.mail_server_id.flatten())
    .bind(b.harness.as_ref().map(|h| json!(h)))
    .bind(b.character.as_deref())
    .bind(b.character_color.is_some())
    .bind(b.character_color.clone().flatten().map(|c| c.to_lowercase()))
    .execute(&mut *tx)
    .await?;
    if let Some(access) = &b.access {
        set_access(&mut tx, a.org_id, id, access).await?;
    }
    tx.commit().await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.update", &a.name).await;
    if let Some(access) = &b.access {
        audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.access", &access_line(&st, id, access).await?)
            .await;
    }
    let (a, _) = load(&st, &actor, id).await?;
    Ok(Json(agent_json(&st, &a).await?))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    sqlx::query("DELETE FROM agents WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.delete", &a.name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SetVms {
    vm_ids: Vec<Uuid>,
    default: Option<Uuid>,
}

pub async fn set_vms(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SetVms>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let mut ids = b.vm_ids;
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(bad("an agent needs at least one computer"));
    }
    // Those it has already stay, whether or not the person sees them.
    let had: Vec<Uuid> =
        sqlx::query_scalar("SELECT vm_id FROM agent_vms WHERE agent_id = $1").bind(id).fetch_all(&st.db).await?;
    let new: Vec<Uuid> = ids.iter().filter(|v| !had.contains(v)).copied().collect();
    check_vms(&st, &acc, a.team_id, &new).await?;
    let default = b.default.filter(|d| ids.contains(d)).unwrap_or(ids[0]);
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM agent_vms WHERE agent_id = $1").bind(id).execute(&mut *tx).await?;
    for vm in &ids {
        sqlx::query("INSERT INTO agent_vms (agent_id, vm_id, is_default) VALUES ($1,$2,$3)")
            .bind(id)
            .bind(vm)
            .bind(*vm == default)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(&actor),
        "agent.vms",
        &format!("{} · {} computers", a.name, ids.len()),
    )
    .await;
    let (a, _) = load(&st, &actor, id).await?;
    Ok(Json(agent_json(&st, &a).await?))
}

// ---- MCP servers ----

pub async fn list_mcp(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    type Row = (
        Uuid,
        String,
        String,
        Option<String>,
        Vec<String>,
        Option<String>,
        bool,
        Option<Uuid>,
        bool,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, transport, command, args, url, env_enc IS NOT NULL, created_by_agent, oauth_enc IS NOT NULL, oauth_issuer, oauth_error
         FROM mcp_servers WHERE agent_id = $1 ORDER BY name",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, tr, cmd, args, url, has_env, by_agent, oauth, issuer, oauth_error)| json!({
            "id": id, "name": name, "transport": tr, "command": cmd, "args": args, "url": url, "has_env": has_env,
            "added_by_agent": by_agent.is_some(),
            // How it signs in: `oauth`, `headers` (or `env` for stdio) or `none`.
            "auth": if oauth { "oauth" } else if has_env { if tr == "http" { "headers" } else { "env" } } else { "none" },
            "oauth_issuer": issuer, "oauth_error": oauth_error,
        }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct McpBody {
    name: String,
    transport: String,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    url: Option<String>,
    /// Environment variables (stdio) or HTTP headers (http). Stored encrypted.
    #[serde(default)]
    env: std::collections::HashMap<String, String>,
}

pub async fn add_mcp(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<McpBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let name = b.name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(bad("MCP server names use letters, digits, '-' or '_'"));
    }
    match b.transport.as_str() {
        "stdio" if b.command.as_deref().is_some_and(|c| !c.trim().is_empty()) => {}
        "http" if b.url.as_deref().is_some_and(|u| u.starts_with("http://") || u.starts_with("https://")) => {}
        "stdio" => return Err(bad("stdio servers need a command")),
        "http" => return Err(bad("http servers need an http(s) URL")),
        _ => return Err(bad("transport must be stdio or http")),
    }
    let env = (!b.env.is_empty()).then(|| st.crypto.seal(&serde_json::to_vec(&b.env).unwrap_or_default()));
    let mid = Uuid::new_v4();
    sqlx::query("INSERT INTO mcp_servers (id, agent_id, name, transport, command, args, url, env_enc) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(mid)
        .bind(id)
        .bind(name)
        .bind(&b.transport)
        .bind(b.command.as_deref().map(str::trim))
        .bind(&b.args)
        .bind(&b.url)
        .bind(env)
        .execute(&st.db)
        .await?;
    // Make sure the agent can use MCP tools.
    sqlx::query("UPDATE agents SET tools = array_append(tools, 'mcp') WHERE id = $1 AND NOT ('mcp' = ANY(tools))")
        .bind(id)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.mcp.add", &format!("{} · {name}", a.name)).await;
    Ok(Json(json!({ "id": mid })))
}

pub async fn delete_mcp(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, mid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    sqlx::query("DELETE FROM mcp_servers WHERE id = $1 AND agent_id = $2").bind(mid).bind(id).execute(&st.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ---- Memory ----

#[derive(Deserialize)]
pub struct MemoryQuery {
    /// Search instead of listing.
    q: Option<String>,
    offset: Option<i64>,
    limit: Option<i64>,
}

type MemoryRow = (String, String, String, Option<Uuid>, chrono::DateTime<chrono::Utc>, Option<String>);

pub async fn list_memories(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<MemoryQuery>,
) -> ApiResult<Json<Value>> {
    let (a, _) = load(&st, &actor, id).await?;
    let key: Option<String> = sqlx::query_scalar(
        "SELECT p.kind || ':' || o.embedding_model FROM organizations o
         JOIN provider_credentials p ON p.id = o.embedding_credential_id WHERE o.id = $1",
    )
    .bind(a.org_id)
    .fetch_optional(&st.db)
    .await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_memories WHERE agent_id = $1")
        .bind(id)
        .fetch_one(&st.db)
        .await?;
    let item = |(name, desc, content, session, at, k): MemoryRow, score: Option<f64>| {
        json!({
            "name": name, "description": desc, "content": content, "session_id": session, "updated_at": at,
            "indexed": key.is_some() && k == key, "score": score,
        })
    };
    if let Some(query) = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let limit = q.limit.unwrap_or(20).clamp(1, 100);
        let r = runtime::memory::search(&st, id, a.org_id, query, limit).await.map_err(anyhow::Error::msg)?;
        let items: Vec<Value> = r
            .hits
            .into_iter()
            .map(|h| {
                let row = (h.name, h.description, h.content, None, h.updated_at, None);
                let mut v = item(row, Some(h.score));
                v["indexed"] = json!(r.semantic);
                v
            })
            .collect();
        return Ok(Json(json!({
            "total": total, "items": items, "search": if r.semantic { "semantic" } else { "keyword" }, "note": r.note,
            "embedding": key,
        })));
    }
    let rows: Vec<MemoryRow> = sqlx::query_as(
        "SELECT name, description, content, session_id, updated_at, embedding_key FROM agent_memories
         WHERE agent_id = $1 ORDER BY updated_at DESC, name LIMIT $2 OFFSET $3",
    )
    .bind(id)
    .bind(q.limit.unwrap_or(200).clamp(1, 500))
    .bind(q.offset.unwrap_or(0).max(0))
    .fetch_all(&st.db)
    .await?;
    let items: Vec<Value> = rows.into_iter().map(|r| item(r, None)).collect();
    Ok(Json(json!({ "total": total, "items": items, "search": null, "note": null, "embedding": key })))
}

pub async fn get_long_term_memory(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    let (content, at) = runtime::memory::get_long_term(&st, id).await.map_err(anyhow::Error::msg)?;
    Ok(Json(json!({ "content": content, "updated_at": at, "max": runtime::memory::MAX_LONG_TERM })))
}

#[derive(Deserialize)]
pub struct LongTermBody {
    content: String,
}

pub async fn set_long_term_memory(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<LongTermBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    runtime::memory::set_long_term(&st, id, None, &b.content).await.map_err(bad)?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.long_term_memory.edit", &a.name).await;
    let (content, at) = runtime::memory::get_long_term(&st, id).await.map_err(anyhow::Error::msg)?;
    Ok(Json(json!({ "content": content, "updated_at": at, "max": runtime::memory::MAX_LONG_TERM })))
}

pub async fn delete_memory(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, name)): Path<(Uuid, String)>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let r = sqlx::query("DELETE FROM agent_memories WHERE agent_id = $1 AND name = $2")
        .bind(id)
        .bind(&name)
        .execute(&st.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound("memory".into()));
    }
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.memory.delete", &format!("{} · {name}", a.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}

// ---- Sessions / tasks ----

#[derive(Deserialize)]
pub struct SessionQuery {
    kind: Option<String>,
    limit: Option<i64>,
    /// Keyword search over the sessions' messages.
    q: Option<String>,
}

pub async fn list_sessions(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<SessionQuery>,
) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let hits = match search {
        Some(query) => {
            runtime::history::search(&st, id, query, None, limit as usize).await.map_err(anyhow::Error::msg)?
        }
        None => Vec::new(),
    };
    let ids: Vec<Uuid> = hits.iter().map(|h| h.id).collect();
    type Row = (
        Uuid,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        i64,
        i64,
        i64,
        chrono::DateTime<chrono::Utc>,
        chrono::DateTime<chrono::Utc>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT s.id, s.kind, s.title, s.status, s.error, u.name, s.input_tokens, s.output_tokens, s.cache_read_tokens, s.created_at, s.updated_at
         FROM sessions s LEFT JOIN users u ON u.id = s.created_by
         WHERE s.agent_id = $1 AND ($2::text IS NULL OR s.kind = $2) AND (NOT $4 OR s.id = ANY($5))
         ORDER BY s.updated_at DESC LIMIT $3",
    )
    .bind(id)
    .bind(q.kind)
    .bind(limit)
    .bind(search.is_some())
    .bind(&ids)
    .fetch_all(&st.db)
    .await?;
    let mut out: Vec<Value> = rows
        .into_iter()
        .map(|(id, kind, title, status, error, by, it, ot, cr, c, u)| {
            json!({
                "id": id, "kind": kind, "title": title, "status": status, "error": error, "created_by": by,
                "input_tokens": it, "output_tokens": ot, "cache_read_tokens": cr, "created_at": c, "updated_at": u,
            })
        })
        .collect();
    if search.is_some() {
        // Keep the search ranking and add where each session matched.
        let rank = |v: &Value| ids.iter().position(|i| v["id"] == json!(i)).unwrap_or(usize::MAX);
        out.sort_by_key(rank);
        for v in &mut out {
            if let Some(h) = hits.iter().find(|h| v["id"] == json!(h.id)) {
                v["matches"] = json!(h.matches);
                v["snippets"] = json!(h
                    .snippets
                    .iter()
                    .map(|s| json!({ "message_id": s.message_id, "role": s.role, "text": s.text }))
                    .collect::<Vec<_>>());
            }
        }
    }
    Ok(Json(json!(out)))
}

pub async fn create_session(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (a, _) = load(&st, &actor, id).await?;
    let sid = Uuid::new_v4();
    let kind = if actor.key.is_some() { "api" } else { "chat" };
    sqlx::query("INSERT INTO sessions (id, agent_id, org_id, kind, created_by) VALUES ($1,$2,$3,$4,$5)")
        .bind(sid)
        .bind(a.id)
        .bind(a.org_id)
        .bind(kind)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "id": sid, "kind": kind })))
}

#[derive(Deserialize)]
pub struct TaskBody {
    prompt: String,
}

/// Run a one-off task in the background. Poll GET /api/sessions/{id} for the result.
pub async fn create_task(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<TaskBody>,
) -> ApiResult<Json<Value>> {
    let (a, _) = load(&st, &actor, id).await?;
    if b.prompt.trim().is_empty() {
        return Err(bad("prompt is required"));
    }
    let kind = if actor.key.is_some() { "api" } else { "task" };
    let sid = runtime::start_session(&st, a.id, a.org_id, kind, Some(actor.user_id), &b.prompt).await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.task", &a.name).await;
    Ok(Json(json!({ "session_id": sid, "status": "queued" })))
}

// ---- Hooks ----

pub async fn list_hooks(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    type Row =
        (Uuid, String, String, Vec<String>, bool, i32, bool, Option<String>, Option<chrono::DateTime<chrono::Utc>>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, event, url, tools, blocking, timeout_ms, enabled, last_status, last_at FROM agent_hooks WHERE agent_id = $1 ORDER BY created_at",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, event, url, tools, blocking, timeout_ms, enabled, status, at)| json!({
            "id": id, "event": event, "url": url, "tools": tools, "blocking": blocking, "timeout_ms": timeout_ms,
            "enabled": enabled, "last_status": status, "last_at": at,
        }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct HookBody {
    event: Option<String>,
    url: Option<String>,
    tools: Option<Vec<String>>,
    blocking: Option<bool>,
    timeout_ms: Option<i32>,
    enabled: Option<bool>,
}

fn check_hook(event: &str, url: &str, timeout_ms: i32, tools: &[String]) -> ApiResult<()> {
    if !runtime::hooks::EVENTS.contains(&event) {
        return Err(bad("event must be before_tool, after_tool or run_end"));
    }
    let ok = reqwest::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some());
    if !ok {
        return Err(bad("a hook needs an http(s) URL"));
    }
    if !(500..=runtime::hooks::MAX_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(bad("the timeout is between 0.5 and 30 seconds"));
    }
    if tools.len() > 50 || tools.iter().any(|t| t.trim().is_empty() || t.len() > 100) {
        return Err(bad("list up to 50 tool names or globs"));
    }
    Ok(())
}

pub async fn add_hook(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<HookBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let event = b.event.unwrap_or_default();
    let url = b.url.unwrap_or_default().trim().to_string();
    let tools: Vec<String> = b.tools.unwrap_or_default().into_iter().map(|t| t.trim().to_string()).collect();
    let timeout_ms = b.timeout_ms.unwrap_or(5000);
    check_hook(&event, &url, timeout_ms, &tools)?;
    let secret = crate::crypto::token("gxhook_");
    let hid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO agent_hooks (id, agent_id, event, url, tools, blocking, timeout_ms, secret_enc, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(hid)
    .bind(id)
    .bind(&event)
    .bind(&url)
    .bind(&tools)
    .bind(event == "before_tool" && b.blocking.unwrap_or(false))
    .bind(timeout_ms)
    .bind(st.crypto.seal(secret.as_bytes()))
    .bind(actor.user_id)
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.hook.add", &format!("{} · {event} · {url}", a.name))
        .await;
    // The secret is shown once; rotate to get a new one.
    Ok(Json(json!({ "id": hid, "secret": secret })))
}

pub async fn update_hook(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, hid)): Path<(Uuid, Uuid)>,
    Json(b): Json<HookBody>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let cur: (String, String, Vec<String>, bool, i32, bool) = sqlx::query_as(
        "SELECT event, url, tools, blocking, timeout_ms, enabled FROM agent_hooks WHERE id = $1 AND agent_id = $2",
    )
    .bind(hid)
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("hook".into()))?;
    let event = b.event.unwrap_or(cur.0);
    let url = b.url.map(|u| u.trim().to_string()).unwrap_or(cur.1);
    let tools = b.tools.map(|t| t.into_iter().map(|x| x.trim().to_string()).collect()).unwrap_or(cur.2);
    let timeout_ms = b.timeout_ms.unwrap_or(cur.4);
    check_hook(&event, &url, timeout_ms, &tools)?;
    let blocking = event == "before_tool" && b.blocking.unwrap_or(cur.3);
    sqlx::query("UPDATE agent_hooks SET event = $3, url = $4, tools = $5, blocking = $6, timeout_ms = $7, enabled = $8 WHERE id = $1 AND agent_id = $2")
        .bind(hid)
        .bind(id)
        .bind(&event)
        .bind(&url)
        .bind(&tools)
        .bind(blocking)
        .bind(timeout_ms)
        .bind(b.enabled.unwrap_or(cur.5))
        .execute(&st.db)
        .await?;
    audit::record(
        &st.db,
        Some(a.org_id),
        By::User(&actor),
        "agent.hook.update",
        &format!("{} · {event} · {url}", a.name),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_hook(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, hid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let url: Option<String> =
        sqlx::query_scalar("DELETE FROM agent_hooks WHERE id = $1 AND agent_id = $2 RETURNING url")
            .bind(hid)
            .bind(id)
            .fetch_optional(&st.db)
            .await?;
    if let Some(u) = url {
        audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.hook.delete", &format!("{} · {u}", a.name))
            .await;
    }
    Ok(Json(json!({ "ok": true })))
}

/// A new secret for the hook, shown once.
pub async fn rotate_hook(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, hid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let secret = crate::crypto::token("gxhook_");
    let n = sqlx::query("UPDATE agent_hooks SET secret_enc = $3 WHERE id = $1 AND agent_id = $2")
        .bind(hid)
        .bind(id)
        .bind(st.crypto.seal(secret.as_bytes()))
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound("hook".into()));
    }
    audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.hook.rotate", &a.name).await;
    Ok(Json(json!({ "secret": secret })))
}

/// Send a ping to the hook now.
pub async fn test_hook(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, hid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM agent_hooks WHERE id = $1 AND agent_id = $2)")
        .bind(hid)
        .bind(id)
        .fetch_one(&st.db)
        .await?;
    if !exists {
        return Err(AppError::NotFound("hook".into()));
    }
    Ok(Json(match runtime::hooks::test(&st, hid).await {
        Ok(body) => json!({ "ok": true, "response": body }),
        Err(e) => json!({ "ok": false, "error": e }),
    }))
}

// ---- Memory review ----

pub async fn memory_suggestions(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    load(&st, &actor, id).await?;
    type Row = (
        Uuid,
        String,
        Value,
        String,
        String,
        Option<String>,
        Option<Uuid>,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
        Option<chrono::DateTime<chrono::Utc>>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT m.id, m.kind, m.change, m.reason, m.status, m.error, m.session_id, s.title, m.created_at, m.decided_at
         FROM memory_suggestions m LEFT JOIN sessions s ON s.id = m.session_id
         WHERE m.agent_id = $1 AND (m.status = 'pending' OR m.created_at > now() - interval '7 days')
         ORDER BY (m.status = 'pending') DESC, m.created_at DESC LIMIT 50",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(sid, kind, change, reason, status, error, session, title, at, decided)| json!({
            "id": sid, "kind": kind, "change": change, "reason": reason, "status": status, "error": error,
            "session": session.map(|s| json!({ "id": s, "title": title })), "created_at": at, "decided_at": decided,
        }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct DecideSuggestion {
    apply: bool,
}

pub async fn decide_suggestion(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, sid)): Path<(Uuid, Uuid)>,
    Json(b): Json<DecideSuggestion>,
) -> ApiResult<Json<Value>> {
    let (a, acc) = load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, a.team_id, a.created_by)?;
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM memory_suggestions WHERE id = $1 AND agent_id = $2")
            .bind(sid)
            .bind(id)
            .fetch_optional(&st.db)
            .await?;
    match status.as_deref() {
        None => return Err(AppError::NotFound("suggestion".into())),
        Some("pending" | "failed") => {}
        Some(_) => return Err(AppError::Conflict("this suggestion was already decided".into())),
    }
    if b.apply {
        runtime::review::apply(&st, &a, sid, Some(actor.user_id)).await.map_err(bad)?;
        audit::record(&st.db, Some(a.org_id), By::User(&actor), "agent.memory.apply", &a.name).await;
    } else {
        sqlx::query(
            "UPDATE memory_suggestions SET status = 'rejected', decided_by = $2, decided_at = now() WHERE id = $1",
        )
        .bind(sid)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod character_tests {
    use super::*;

    #[test]
    fn colours_are_six_hex_digits() {
        assert!(is_color("#f5402c") && is_color("#F5402C"));
        for c in ["", "f5402c", "#fff", "#f5402c0", "#gggggg", "red", "#é1234"] {
            assert!(!is_color(c), "{c}");
        }
    }

    #[test]
    fn new_agents_get_the_least_used_character() {
        assert_eq!(least_used(&[]), "exi");
        assert_eq!(least_used(&[("exi".into(), 1)]), "nova");
        let mut all: Vec<(String, i64)> = CHARACTERS.iter().map(|c| (c.to_string(), 2)).collect();
        assert_eq!(least_used(&all), "exi");
        all[5].1 = 1;
        assert_eq!(least_used(&all), CHARACTERS[5]);
    }
}
