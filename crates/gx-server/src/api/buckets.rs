//! S3 buckets an organization connects (Storage): storage its agents share. What one
//! agent saves there, the other agents with the bucket find and use; each file an agent
//! saves is recorded with who saved it and its note (`bucket_objects`).
//!
//! Org admins connect org-wide buckets; members of a team connect the team's own. The
//! secret key is sealed and never shown again. A bucket goes to every agent of its
//! organization or team (`agents_access`), or to agents one by one, to read or to read
//! and write, from someone who manages both the agent and the bucket.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::{org_access, Access, Res},
    s3,
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

/// A connection's stored settings, without its secret.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    org_id: Uuid,
    team_id: Option<Uuid>,
    name: String,
    endpoint: String,
    region: String,
    bucket: String,
    prefix: String,
    path_style: bool,
    access_key_id: String,
    created_by: Option<Uuid>,
    created_at: chrono::DateTime<chrono::Utc>,
    checked_at: Option<chrono::DateTime<chrono::Utc>>,
    last_error: Option<String>,
    /// `none`, or what every agent of the bucket's organization or team may do.
    agents_access: String,
}

const COLS: &str = "id, org_id, team_id, name, endpoint, region, bucket, prefix, path_style, access_key_id, created_by, created_at, checked_at, last_error, agents_access";

/// What `agents_access` may be.
const AGENTS_ACCESS: [&str; 3] = ["none", "read", "write"];

async fn row(st: &AppState, id: Uuid) -> ApiResult<Row> {
    sqlx::query_as(&format!("SELECT {COLS} FROM buckets WHERE id = $1"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("bucket".into()))
}

/// The connection to use, secret included.
pub async fn connection(st: &AppState, id: Uuid) -> anyhow::Result<s3::Bucket> {
    let (endpoint, region, bucket, prefix, path_style, access_key, secret): (
        String,
        String,
        String,
        String,
        bool,
        String,
        Vec<u8>,
    ) = sqlx::query_as(
        "SELECT endpoint, region, bucket, prefix, path_style, access_key_id, secret_enc FROM buckets WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("the bucket connection was removed"))?;
    Ok(s3::Bucket { endpoint, region, bucket, prefix, path_style, access_key, secret: st.crypto.open_string(&secret)? })
}

/// The bucket, if the caller may see it.
async fn visible(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Row, Access)> {
    let r = row(st, id).await?;
    let acc = org_access(&st.db, actor, r.org_id).await?;
    if !acc.can_view(Res::Storage, r.team_id) {
        return Err(AppError::NotFound("bucket".into()));
    }
    Ok((r, acc))
}

async fn managed(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Row, Access)> {
    let (r, acc) = visible(st, actor, id).await?;
    acc.require_manage(Res::Storage, r.team_id, r.created_by)?;
    Ok((r, acc))
}

fn row_json(r: &Row, acc: &Access) -> Value {
    json!({
        "id": r.id, "name": r.name, "team_id": r.team_id, "endpoint": r.endpoint, "region": r.region,
        "bucket": r.bucket, "prefix": r.prefix, "path_style": r.path_style, "access_key_id": r.access_key_id,
        "created_at": r.created_at, "checked_at": r.checked_at, "last_error": r.last_error,
        "agents_access": r.agents_access,
        "can_manage": acc.can_manage(Res::Storage, r.team_id, r.created_by),
    })
}

/// `GET /api/orgs/{org}/buckets`: the connections the caller sees, with how many agents
/// were given each one by one, and how many chat files from earlier releases are still being
/// moved out of it.
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let rows: Vec<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM buckets WHERE org_id = $1 ORDER BY lower(name)"))
        .bind(org)
        .fetch_all(&st.db)
        .await?;
    let counts: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "SELECT b.id, (SELECT COUNT(*) FROM agent_buckets ab WHERE ab.bucket_id = b.id),
                (SELECT COUNT(*) FROM attachments a WHERE a.bucket_id = b.id)
         FROM buckets b WHERE b.org_id = $1",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .iter()
        .filter(|r| acc.can_view(Res::Storage, r.team_id))
        .map(|r| {
            let (agents, stored) = counts.iter().find(|c| c.0 == r.id).map(|c| (c.1, c.2)).unwrap_or_default();
            let mut v = row_json(r, &acc);
            v["agent_count"] = json!(agents);
            v["chat_files"] = json!(stored);
            v
        })
        .collect::<Vec<_>>())))
}

#[derive(Deserialize, Default)]
pub struct Body {
    name: Option<String>,
    /// On create only: the team the bucket belongs to.
    team_id: Option<Uuid>,
    endpoint: Option<String>,
    region: Option<String>,
    bucket: Option<String>,
    prefix: Option<String>,
    path_style: Option<bool>,
    access_key_id: Option<String>,
    /// Left out on update to keep the stored one.
    secret_access_key: Option<String>,
    /// `none`, `read` or `write`: what every agent of the organization (or team) may do.
    agents_access: Option<String>,
}

/// Names agents use in the `s3` tool: letters, digits, '-', '_' and '.'.
fn check_name(n: &str) -> ApiResult<()> {
    let ok = (1..=64).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if ok {
        Ok(())
    } else {
        Err(bad("names are 1–64 letters, digits, '-', '_' or '.', so agents can name the bucket in a tool call"))
    }
}

struct Checked {
    name: String,
    endpoint: String,
    region: String,
    bucket: String,
    prefix: String,
    path_style: bool,
    access_key_id: String,
    agents_access: String,
}

/// The settings to store, from the body over what is stored (`old`).
fn check(b: &Body, old: Option<&Row>) -> ApiResult<Checked> {
    let pick = |v: &Option<String>, o: Option<&String>| -> String {
        v.as_deref().map(str::trim).map(str::to_string).or(o.cloned()).unwrap_or_default()
    };
    let name = pick(&b.name, old.map(|o| &o.name));
    check_name(&name)?;
    let endpoint = s3::normalize_endpoint(&pick(&b.endpoint, old.map(|o| &o.endpoint))).map_err(bad)?;
    let mut region = pick(&b.region, old.map(|o| &o.region));
    if region.is_empty() {
        region = "us-east-1".into();
    }
    if region.len() > 40 || !region.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(bad("the region looks like us-east-1 (or auto for Cloudflare R2)"));
    }
    let bucket = pick(&b.bucket, old.map(|o| &o.bucket));
    s3::check_bucket_name(&bucket).map_err(bad)?;
    let prefix = s3::normalize_prefix(&pick(&b.prefix, old.map(|o| &o.prefix))).map_err(bad)?;
    let access_key_id = pick(&b.access_key_id, old.map(|o| &o.access_key_id));
    if access_key_id.is_empty() || access_key_id.len() > 256 || access_key_id.chars().any(char::is_whitespace) {
        return Err(bad("enter the access key ID"));
    }
    let path_style = b.path_style.or(old.map(|o| o.path_style)).unwrap_or(false);
    let agents_access = pick(&b.agents_access, old.map(|o| &o.agents_access));
    let agents_access = if agents_access.is_empty() { "none".to_string() } else { agents_access };
    if !AGENTS_ACCESS.contains(&agents_access.as_str()) {
        return Err(bad("agents_access is none, read or write"));
    }
    Ok(Checked { name, endpoint, region, bucket, prefix, path_style, access_key_id, agents_access })
}

fn secret(b: &Body) -> ApiResult<Option<String>> {
    match b.secret_access_key.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) if s.len() > 512 => Err(bad("the secret key is too long")),
        Some(s) => Ok(Some(s.to_string())),
    }
}

fn name_taken(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(d) if d.is_unique_violation() => bad("a bucket with this name is already connected"),
        e => e.into(),
    }
}

/// `POST /api/orgs/{org}/buckets`
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    if let Some(t) = b.team_id {
        let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM teams WHERE id = $1 AND org_id = $2)")
            .bind(t)
            .bind(org)
            .fetch_one(&st.db)
            .await?;
        if !ours {
            return Err(bad("unknown team"));
        }
    }
    acc.require_create(Res::Storage, b.team_id)?;
    let c = check(&b, None)?;
    let secret = secret(&b)?.ok_or_else(|| bad("enter the secret access key"))?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO buckets (id, org_id, team_id, name, endpoint, region, bucket, prefix, path_style, access_key_id, secret_enc, created_by, agents_access)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
    )
    .bind(id)
    .bind(org)
    .bind(b.team_id)
    .bind(&c.name)
    .bind(&c.endpoint)
    .bind(&c.region)
    .bind(&c.bucket)
    .bind(&c.prefix)
    .bind(c.path_style)
    .bind(&c.access_key_id)
    .bind(st.crypto.seal(secret.as_bytes()))
    .bind(actor.user_id)
    .bind(&c.agents_access)
    .execute(&st.db)
    .await
    .map_err(name_taken)?;
    audit::record(&st.db, Some(org), By::User(&actor), "bucket.create", &format!("{} · {}", c.name, c.bucket)).await;
    if c.agents_access != "none" {
        give_to_all(&st, &actor, org, b.team_id, &c.name, &c.agents_access).await?;
    }
    Ok(Json(json!({ "id": id })))
}

/// `PATCH /api/buckets/{id}`: changes the settings; a missing secret keeps the stored one.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (old, _) = managed(&st, &actor, id).await?;
    let c = check(&b, Some(&old))?;
    let secret = secret(&b)?;
    sqlx::query(
        "UPDATE buckets SET name = $2, endpoint = $3, region = $4, bucket = $5, prefix = $6, path_style = $7,
             access_key_id = $8, secret_enc = COALESCE($9, secret_enc), agents_access = $10, updated_at = now(),
             checked_at = NULL, last_error = NULL
         WHERE id = $1",
    )
    .bind(id)
    .bind(&c.name)
    .bind(&c.endpoint)
    .bind(&c.region)
    .bind(&c.bucket)
    .bind(&c.prefix)
    .bind(c.path_style)
    .bind(&c.access_key_id)
    .bind(secret.map(|s| st.crypto.seal(s.as_bytes())))
    .bind(&c.agents_access)
    .execute(&st.db)
    .await
    .map_err(name_taken)?;
    audit::record(&st.db, Some(old.org_id), By::User(&actor), "bucket.update", &c.name).await;
    if c.agents_access != old.agents_access {
        if c.agents_access == "none" {
            audit::record(
                &st.db,
                Some(old.org_id),
                By::User(&actor),
                "bucket.revoke",
                &format!("{} · all agents", c.name),
            )
            .await;
        } else {
            give_to_all(&st, &actor, old.org_id, old.team_id, &c.name, &c.agents_access).await?;
        }
    }
    Ok(Json(json!({ "ok": true })))
}

/// Every agent of the organization (or of the team) gets a bucket: their storage tool
/// group is turned on, so the bucket shows up in their next session.
async fn give_to_all(
    st: &AppState,
    actor: &Actor,
    org: Uuid,
    team: Option<Uuid>,
    name: &str,
    access: &str,
) -> ApiResult<()> {
    sqlx::query(
        "UPDATE agents SET tools = array_append(tools, 'storage')
         WHERE org_id = $1 AND ($2::uuid IS NULL OR team_id = $2) AND NOT ('storage' = ANY(tools))",
    )
    .bind(org)
    .bind(team)
    .execute(&st.db)
    .await?;
    let who = if team.is_some() { "all agents of the team" } else { "all agents" };
    audit::record(&st.db, Some(org), By::User(actor), "bucket.grant", &format!("{name} ({access}) → {who}")).await;
    Ok(())
}

/// Whether some bucket goes to every agent of the organization or of `team`, for a new
/// agent's tool groups.
pub async fn shared_with_all(st: &AppState, org: Uuid, team: Option<Uuid>) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM buckets WHERE org_id = $1 AND agents_access <> 'none'
                        AND (team_id IS NULL OR team_id IS NOT DISTINCT FROM $2))",
    )
    .bind(org)
    .bind(team)
    .fetch_one(&st.db)
    .await
    .unwrap_or(false)
}

/// `DELETE /api/buckets/{id}`: agents lose it; the objects in it stay. A bucket that
/// still holds chat files from earlier releases stays connected until the server has moved
/// them into the database, or they could no longer be downloaded.
pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (r, _) = managed(&st, &actor, id).await?;
    let files: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM attachments WHERE bucket_id = $1").bind(id).fetch_one(&st.db).await?;
    if files > 0 {
        return Err(AppError::Conflict(format!(
            "{files} chat files are still being moved from this bucket into the database; remove the bucket once that is done (the Storage page shows how many are left)"
        )));
    }
    sqlx::query("DELETE FROM buckets WHERE id = $1").bind(id).execute(&st.db).await?;
    sqlx::query("DELETE FROM bucket_trash WHERE bucket_id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(r.org_id), By::User(&actor), "bucket.delete", &r.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/buckets/{id}/test`: lists the bucket, then writes and deletes a small
/// object, and reports what worked (a failure is a result, not an error).
pub async fn test(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    managed(&st, &actor, id).await?;
    let b = connection(&st, id).await?;
    let started = std::time::Instant::now();
    let read = b.list("", true, None, 5).await;
    let write = match &read {
        Ok(_) => {
            let key = format!(".genesis-x-check-{}", Uuid::new_v4().simple());
            match b.put(&key, b"Genesis X checks that it can write here.".to_vec(), "text/plain").await {
                Ok(()) => b.delete(&key).await.map_err(|e| format!("{e:#}")),
                Err(e) => Err(format!("{e:#}")),
            }
        }
        Err(_) => Err("not tried".into()),
    };
    let error = match (&read, &write) {
        (Err(e), _) => Some(format!("{e:#}")),
        (Ok(_), Err(e)) => Some(format!("reading works, writing does not: {e}")),
        _ => None,
    };
    sqlx::query("UPDATE buckets SET checked_at = now(), last_error = $2 WHERE id = $1")
        .bind(id)
        .bind(&error)
        .execute(&st.db)
        .await?;
    let listed = read.as_ref().map(|l| l.objects.len() + l.folders.len()).unwrap_or(0);
    Ok(Json(json!({
        "ok": error.is_none(), "read": read.is_ok(), "write": write.is_ok(), "error": error,
        "entries": listed, "latency_ms": started.elapsed().as_millis() as u64,
    })))
}

#[derive(Deserialize, Default)]
pub struct ObjectsQuery {
    #[serde(default)]
    prefix: String,
    token: Option<String>,
}

/// `GET /api/buckets/{id}/objects?prefix=reports/`: one level of the bucket, as folders
/// and files, for anyone who sees the bucket.
pub async fn objects(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<ObjectsQuery>,
) -> ApiResult<Json<Value>> {
    visible(&st, &actor, id).await?;
    if !q.prefix.is_empty() {
        s3::check_key(&q.prefix).map_err(bad)?;
    }
    let b = connection(&st, id).await?;
    let l =
        b.list(&q.prefix, true, q.token.as_deref(), 200).await.map_err(|e| AppError::Unavailable(format!("{e:#}")))?;
    let keys: Vec<String> = l.objects.iter().map(|o| o.key.clone()).collect();
    let saved = saved_by(&st, id, &keys).await?;
    Ok(Json(json!({
        "prefix": q.prefix,
        "folders": l.folders,
        "objects": l.objects.iter().map(|o| {
            let s = saved.get(&o.key);
            json!({
                "key": o.key, "size": o.size, "modified": o.modified,
                "saved_by": s.map(|s| &s.0), "note": s.map(|s| &s.1),
            })
        }).collect::<Vec<_>>(),
        "next": l.next,
    })))
}

/// Who saved each of `keys` in a bucket, and the note they left: `key → (agent, note)`,
/// for the keys an agent saved.
pub async fn saved_by(
    st: &AppState,
    bucket: Uuid,
    keys: &[String],
) -> Result<std::collections::HashMap<String, (String, String)>, sqlx::Error> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT key, agent_name, note FROM bucket_objects WHERE bucket_id = $1 AND key = ANY($2)")
            .bind(bucket)
            .bind(keys)
            .fetch_all(&st.db)
            .await?;
    Ok(rows.into_iter().map(|(k, a, n)| (k, (a, n))).collect())
}

#[derive(Deserialize, Default)]
pub struct RecentQuery {
    limit: Option<i64>,
}

/// `GET /api/orgs/{org}/bucket-files`: the files agents saved most recently, in the
/// buckets the caller sees.
pub async fn recent(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<RecentQuery>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let rows: Vec<(
        Uuid,
        Option<Uuid>,
        String,
        String,
        Option<Uuid>,
        String,
        String,
        i64,
        chrono::DateTime<chrono::Utc>,
    )> = sqlx::query_as(
        "SELECT b.id, b.team_id, b.name, o.key, o.agent_id, o.agent_name, o.note, o.size, o.saved_at
             FROM bucket_objects o JOIN buckets b ON b.id = o.bucket_id
             WHERE b.org_id = $1 ORDER BY o.saved_at DESC LIMIT 500",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let limit = q.limit.unwrap_or(20).clamp(1, 100) as usize;
    Ok(Json(json!(rows
        .into_iter()
        .filter(|r| acc.can_view(Res::Storage, r.1))
        .take(limit)
        .map(|(bid, _, bucket, key, agent_id, agent, note, size, at)| json!({
            "bucket_id": bid, "bucket": bucket, "key": key, "agent_id": agent_id, "agent": agent,
            "note": note, "size": size, "saved_at": at,
        }))
        .collect::<Vec<_>>())))
}

// ---- Agents ----

/// `GET /api/agents/{id}/buckets`: the buckets the agent may use, and those the caller
/// could give it.
pub async fn agent_buckets(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (agent, acc) = super::agents::load(&st, &actor, id).await?;
    let given: Vec<(Uuid, String, String, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT b.id, b.name, b.bucket, ab.access, b.team_id FROM agent_buckets ab JOIN buckets b ON b.id = ab.bucket_id
         WHERE ab.agent_id = $1 ORDER BY lower(b.name)",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM buckets WHERE org_id = $1 AND (team_id IS NULL OR team_id IS NOT DISTINCT FROM $2) ORDER BY lower(name)"
    ))
    .bind(agent.org_id)
    .bind(agent.team_id)
    .fetch_all(&st.db)
    .await?;
    let everyone: Vec<&Row> =
        rows.iter().filter(|r| r.agents_access != "none" && !given.iter().any(|g| g.0 == r.id)).collect();
    Ok(Json(json!({
        "buckets": given.iter().map(|(bid, name, bucket, access, team)| json!({
            "id": bid, "name": name, "bucket": bucket, "access": access, "team_id": team,
        })).collect::<Vec<_>>(),
        // Buckets every agent gets, whether given one by one or not.
        "all_agents": everyone.iter().map(|r| json!({
            "id": r.id, "name": r.name, "bucket": r.bucket, "access": r.agents_access, "team_id": r.team_id,
        })).collect::<Vec<_>>(),
        "available": rows.iter().filter(|r| acc.can_manage(Res::Storage, r.team_id, r.created_by)).map(|r| json!({
            "id": r.id, "name": r.name, "bucket": r.bucket, "prefix": r.prefix, "team_id": r.team_id,
        })).collect::<Vec<_>>(),
        "can_manage": acc.can_manage(Res::Agents, agent.team_id, agent.created_by),
    })))
}

#[derive(Deserialize)]
pub struct Grant {
    id: Uuid,
    access: String,
}

#[derive(Deserialize)]
pub struct GrantsBody {
    buckets: Vec<Grant>,
}

/// `PUT /api/agents/{id}/buckets`: `{ buckets: [{ id, access: read|write }] }` replaces
/// what the agent may use. Giving a bucket needs the right to manage it; taking one
/// away needs only the right to manage the agent.
pub async fn put_agent_buckets(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<GrantsBody>,
) -> ApiResult<Json<Value>> {
    let (agent, acc) = super::agents::load(&st, &actor, id).await?;
    acc.require_manage(Res::Agents, agent.team_id, agent.created_by)?;
    let have: Vec<(Uuid, String)> = sqlx::query_as("SELECT bucket_id, access FROM agent_buckets WHERE agent_id = $1")
        .bind(id)
        .fetch_all(&st.db)
        .await?;
    for g in &b.buckets {
        if !["read", "write"].contains(&g.access.as_str()) {
            return Err(bad("access is read or write"));
        }
        if have.iter().any(|(h, a)| *h == g.id && *a == g.access) {
            continue;
        }
        let r = row(&st, g.id).await?;
        if r.org_id != agent.org_id || !acc.can_manage(Res::Storage, r.team_id, r.created_by) {
            return Err(AppError::Forbidden(format!("you cannot give {} to agents", r.name)));
        }
        if r.team_id.is_some() && r.team_id != agent.team_id {
            return Err(bad(format!("{} belongs to another team", r.name)));
        }
        sqlx::query(
            "INSERT INTO agent_buckets (agent_id, bucket_id, access, granted_by) VALUES ($1,$2,$3,$4)
             ON CONFLICT (agent_id, bucket_id) DO UPDATE SET access = EXCLUDED.access, granted_by = EXCLUDED.granted_by",
        )
        .bind(id)
        .bind(g.id)
        .bind(&g.access)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
        audit::record(
            &st.db,
            Some(agent.org_id),
            By::User(&actor),
            "bucket.grant",
            &format!("{} ({}) → {}", r.name, g.access, agent.name),
        )
        .await;
    }
    let keep: Vec<Uuid> = b.buckets.iter().map(|g| g.id).collect();
    let gone = sqlx::query("DELETE FROM agent_buckets WHERE agent_id = $1 AND NOT (bucket_id = ANY($2))")
        .bind(id)
        .bind(&keep)
        .execute(&st.db)
        .await?
        .rows_affected();
    if gone > 0 {
        audit::record(&st.db, Some(agent.org_id), By::User(&actor), "bucket.revoke", &agent.name).await;
    }
    // Buckets are used through the storage tool group.
    if !b.buckets.is_empty() {
        sqlx::query(
            "UPDATE agents SET tools = array_append(tools, 'storage') WHERE id = $1 AND NOT ('storage' = ANY(tools))",
        )
        .bind(id)
        .execute(&st.db)
        .await?;
    }
    agent_buckets(State(st), actor, Path(id)).await
}
