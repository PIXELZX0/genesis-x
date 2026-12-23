use super::roles::{self, Given};
use crate::{
    audit::{self, By},
    auth::Actor,
    crypto::{sha256_hex, token},
    error::{bad, forbidden, ApiResult, AppError},
    mail::{self, Outgoing},
    rbac::{org_access, OrgRole, Perm, Res, TeamRole},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub async fn list(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT o.id, o.name, m.role FROM org_members m JOIN organizations o ON o.id = m.org_id WHERE m.user_id = $1 ORDER BY o.created_at",
    )
    .bind(actor.user_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, role)| json!({ "id": id, "name": name, "role": role }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct NameBody {
    name: String,
}

/// An organization's name as people gave it, without the spaces around it.
fn org_name(name: &str) -> ApiResult<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(bad("name is required"));
    }
    if name.chars().count() > 100 {
        return Err(bad("the name is too long (100 characters at most)"));
    }
    Ok(name)
}

pub async fn create(State(st): State<AppState>, actor: Actor, Json(b): Json<NameBody>) -> ApiResult<Json<Value>> {
    if actor.key.is_some() {
        return Err(forbidden());
    }
    let name = org_name(&b.name)?;
    let id = Uuid::new_v4();
    let mut tx = st.db.begin().await?;
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)").bind(id).bind(name).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO org_members (org_id, user_id, role) VALUES ($1, $2, 'owner')")
        .bind(id)
        .bind(actor.user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit::record(&st.db, Some(id), By::User(&actor), "org.create", name).await;
    Ok(Json(json!({ "id": id, "name": name, "role": "owner" })))
}

/// `PATCH /api/orgs/{org}`: rename the organization.
pub async fn rename(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<NameBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::OrgManage)?;
    let name = org_name(&b.name)?;
    let (old,): (String,) = sqlx::query_as(
        "UPDATE organizations n SET name = $2 FROM (SELECT name FROM organizations WHERE id = $1) o
         WHERE n.id = $1 RETURNING o.name",
    )
    .bind(org)
    .bind(name)
    .fetch_one(&st.db)
    .await?;
    if old != name {
        audit::record(&st.db, Some(org), By::User(&actor), "org.rename", &format!("{old} → {name}")).await;
    }
    Ok(Json(json!({ "ok": true, "name": name })))
}

/// A role as a member or an invitation has it: the built-in one, and the organization's
/// own on top of it.
#[derive(sqlx::FromRow)]
struct RoleCols {
    role: String,
    role_id: Option<Uuid>,
    role_name: Option<String>,
    role_perms: Option<Vec<String>>,
}

impl RoleCols {
    fn given(self) -> Given {
        let custom =
            self.role_id.map(|id| (id, self.role_name.unwrap_or_default(), self.role_perms.unwrap_or_default()));
        Given::new(&self.role, custom)
    }
}

#[derive(sqlx::FromRow)]
struct MemberRow {
    id: Uuid,
    name: String,
    email: String,
    #[sqlx(flatten)]
    role: RoleCols,
    active: Option<chrono::DateTime<chrono::Utc>>,
}

pub async fn members(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let rows: Vec<MemberRow> = sqlx::query_as(
        "SELECT u.id, u.name, u.email, m.role, m.role_id, r.name AS role_name, r.permissions AS role_perms,
                (SELECT MAX(created_at) FROM user_sessions s WHERE s.user_id = u.id) AS active
         FROM org_members m JOIN users u ON u.id = m.user_id LEFT JOIN org_roles r ON r.id = m.role_id
         WHERE m.org_id = $1 ORDER BY m.created_at",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let teams: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT tm.user_id, t.id, t.name, tm.role FROM team_members tm JOIN teams t ON t.id = tm.team_id WHERE t.org_id = $1 ORDER BY t.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|m| {
            let g = m.role.given();
            let t: Vec<Value> =
                teams.iter().filter(|t| t.0 == m.id).map(|t| json!({ "id": t.1, "name": t.2, "role": t.3 })).collect();
            json!({
                "user_id": m.id, "name": m.name, "email": m.email, "role": g.role.as_str(), "role_id": g.role_id,
                "role_name": g.name, "teams": t, "last_active": m.active,
                // Whether the caller may give this person another role, or remove them.
                "can_change": acc.may_assign(g.role, g.perms),
            })
        })
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct AddMember {
    email: String,
    #[serde(default = "member")]
    role: String,
    /// One of the organization's own roles, with `role` member.
    role_id: Option<Uuid>,
}
fn member() -> String {
    "member".into()
}

pub async fn add_member(
    State(st): State<AppState>,
    actor: Actor,
    headers: HeaderMap,
    Path(org): Path<Uuid>,
    Json(b): Json<AddMember>,
) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    a.require(Perm::MembersManage)?;
    let given = roles::asked(&st, org, &b.role, b.role_id).await?;
    a.require_assign(given.role, given.perms)?;
    let email = b.email.trim().to_lowercase();
    let user: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, name FROM users WHERE email = $1").bind(&email).fetch_optional(&st.db).await?;
    let Some((uid, uname)) = user else {
        return invite(&st, &actor, &headers, org, &email, &given).await;
    };
    sqlx::query("INSERT INTO org_members (org_id, user_id, role, role_id) VALUES ($1,$2,$3,$4)")
        .bind(org)
        .bind(uid)
        .bind(given.role.as_str())
        .bind(given.role_id)
        .execute(&st.db)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict("already a member".into()),
            o => o,
        })?;
    // A link sent before they had an account must not let them back in later.
    sqlx::query("DELETE FROM org_invites WHERE org_id = $1 AND email = $2")
        .bind(org)
        .bind(&email)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(org), By::User(&actor), "member.add", &format!("{uname} → {}", given.label())).await;
    Ok(Json(json!({ "user_id": uid })))
}

/// How long an invitation link works.
const INVITE_DAYS: i32 = 7;

/// Invite someone without an account: the link is mailed when system email is set up,
/// and handed back either way, to copy. Inviting the same address again makes a new
/// link and the old one stops working.
async fn invite(
    st: &AppState,
    actor: &Actor,
    headers: &HeaderMap,
    org: Uuid,
    email: &str,
    given: &Given,
) -> ApiResult<Json<Value>> {
    let smtp = mail::system(st).await?;
    mail::address(email).map_err(bad)?;
    let (org_name,): (String,) =
        sqlx::query_as("SELECT name FROM organizations WHERE id = $1").bind(org).fetch_one(&st.db).await?;
    let tok = token("gxi_");
    let mut tx = st.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO org_invites (id, org_id, email, role, token_hash, invited_by, expires_at, role_id)
         VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(days => $7), $8)
         ON CONFLICT (org_id, email) DO UPDATE SET role = $4, role_id = $8, token_hash = $5, invited_by = $6,
             created_at = now(), expires_at = now() + make_interval(days => $7)
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(org)
    .bind(email)
    .bind(given.role.as_str())
    .bind(sha256_hex(&tok))
    .bind(actor.user_id)
    .bind(INVITE_DAYS)
    .bind(given.role_id)
    .fetch_one(&mut *tx)
    .await?;
    let path = format!("/login?invite={tok}");
    if let Some(smtp) = &smtp {
        let (subject, text) = mail::invite_mail(mail::lang(headers), &actor.name, &org_name, &mail::link(st, &path));
        // With email set up, keep the invitation only if its email went out.
        smtp.send(&Outgoing { to: vec![email.into()], subject, text, ..Default::default() })
            .await
            .map_err(|e| AppError::Unavailable(format!("cannot send the invitation email: {e}")))?;
    }
    tx.commit().await?;
    audit::record(&st.db, Some(org), By::User(actor), "member.invite", &format!("{email} → {}", given.label())).await;
    // The token is stored only as a hash, so this is the one time the link can be shown.
    Ok(Json(json!({
        "invited": true, "invite_id": id, "email": email, "mailed": smtp.is_some(),
        "link": mail::link(st, &path), "path": path,
    })))
}

/// `GET /api/orgs/{org}/invites`: invitations not yet accepted.
pub async fn invites(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::MembersManage)?;
    let rows: Vec<(
        Uuid,
        String,
        String,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
        chrono::DateTime<chrono::Utc>,
    )> = sqlx::query_as(
        "SELECT i.id, i.email, i.role, i.role_id, r.name, u.name, i.created_at, i.expires_at FROM org_invites i
             LEFT JOIN org_roles r ON r.id = i.role_id LEFT JOIN users u ON u.id = i.invited_by WHERE i.org_id = $1 ORDER BY i.created_at DESC",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, email, role, role_id, role_name, by, at, exp)| json!({
            "id": id, "email": email, "role": role, "role_id": role_id, "role_name": role_name, "invited_by": by, "created_at": at, "expires_at": exp,
            "expired": exp < chrono::Utc::now(),
        }))
        .collect::<Vec<_>>())))
}

/// `DELETE /api/orgs/{org}/invites/{id}`: withdraw an invitation.
pub async fn delete_invite(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::MembersManage)?;
    let row: Option<(String,)> =
        sqlx::query_as("DELETE FROM org_invites WHERE id = $1 AND org_id = $2 RETURNING email")
            .bind(id)
            .bind(org)
            .fetch_optional(&st.db)
            .await?;
    let (email,) = row.ok_or_else(|| AppError::NotFound("invitation".into()))?;
    audit::record(&st.db, Some(org), By::User(&actor), "member.uninvite", &email).await;
    Ok(Json(json!({ "ok": true })))
}

async fn owner_count(st: &AppState, org: Uuid) -> ApiResult<i64> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM org_members WHERE org_id = $1 AND role = 'owner'")
        .bind(org)
        .fetch_one(&st.db)
        .await?;
    Ok(n)
}

/// The role a member has, and their name.
async fn role_of(st: &AppState, org: Uuid, user: Uuid) -> ApiResult<(Given, String)> {
    #[derive(sqlx::FromRow)]
    struct Row {
        name: String,
        #[sqlx(flatten)]
        role: RoleCols,
    }
    let r: Row = sqlx::query_as(
        "SELECT u.name, m.role, m.role_id, r.name AS role_name, r.permissions AS role_perms
         FROM org_members m JOIN users u ON u.id = m.user_id LEFT JOIN org_roles r ON r.id = m.role_id
         WHERE m.org_id = $1 AND m.user_id = $2",
    )
    .bind(org)
    .bind(user)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("member".into()))?;
    Ok((r.role.given(), r.name))
}

#[derive(Deserialize)]
pub struct MemberRoleBody {
    role: String,
    /// One of the organization's own roles, with `role` member.
    role_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct RoleBody {
    role: String,
}

pub async fn set_role(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, user)): Path<(Uuid, Uuid)>,
    Json(b): Json<MemberRoleBody>,
) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    a.require(Perm::MembersManage)?;
    let new = roles::asked(&st, org, &b.role, b.role_id).await?;
    let (cur, name) = role_of(&st, org, user).await?;
    a.require_assign(cur.role, cur.perms)?;
    a.require_assign(new.role, new.perms)?;
    if cur.role == OrgRole::Owner && new.role != OrgRole::Owner && owner_count(&st, org).await? <= 1 {
        return Err(bad("an organization needs at least one owner"));
    }
    sqlx::query("UPDATE org_members SET role = $3, role_id = $4 WHERE org_id = $1 AND user_id = $2")
        .bind(org)
        .bind(user)
        .bind(new.role.as_str())
        .bind(new.role_id)
        .execute(&st.db)
        .await?;
    audit::record(
        &st.db,
        Some(org),
        By::User(&actor),
        "member.role",
        &format!("{name}: {} → {}", cur.label(), new.label()),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn remove_member(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, user)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    if user != actor.user_id {
        a.require(Perm::MembersManage)?;
    }
    let (cur, name) = role_of(&st, org, user).await?;
    if user != actor.user_id {
        a.require_assign(cur.role, cur.perms)?;
    }
    if cur.role == OrgRole::Owner && owner_count(&st, org).await? <= 1 {
        return Err(bad("an organization needs at least one owner"));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM team_members WHERE user_id = $2 AND team_id IN (SELECT id FROM teams WHERE org_id = $1)")
        .bind(org)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM org_members WHERE org_id = $1 AND user_id = $2")
        .bind(org)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM api_keys WHERE org_id = $1 AND user_id = $2")
        .bind(org)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit::record(&st.db, Some(org), By::User(&actor), "member.remove", &name).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn teams(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<(Uuid, String, Option<i32>, Option<i32>, i64, i64)> = sqlx::query_as(
        "SELECT t.id, t.name, t.max_vms, t.max_agents,
                (SELECT COUNT(*) FROM vms WHERE team_id = t.id), (SELECT COUNT(*) FROM agents WHERE team_id = t.id)
         FROM teams t WHERE t.org_id = $1 ORDER BY t.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let members: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT tm.team_id, u.id, u.name, tm.role FROM team_members tm JOIN users u ON u.id = tm.user_id JOIN teams t ON t.id = tm.team_id WHERE t.org_id = $1 ORDER BY u.name",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, max_vms, max_agents, vms, agents)| {
            let m: Vec<Value> = members.iter().filter(|m| m.0 == id).map(|m| json!({ "user_id": m.1, "name": m.2, "role": m.3 })).collect();
            json!({ "id": id, "name": name, "max_vms": max_vms, "max_agents": max_agents, "vm_count": vms, "agent_count": agents, "members": m })
        })
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct TeamBody {
    name: Option<String>,
    max_vms: Option<i32>,
    max_agents: Option<i32>,
    #[serde(default)]
    clear_limits: bool,
}

pub async fn create_team(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<TeamBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::TeamsManage)?;
    let name = b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad("name is required"))?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO teams (id, org_id, name, max_vms, max_agents) VALUES ($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(org)
        .bind(name)
        .bind(b.max_vms)
        .bind(b.max_agents)
        .execute(&st.db)
        .await?;
    audit::record(&st.db, Some(org), By::User(&actor), "team.create", name).await;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_team(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, team)): Path<(Uuid, Uuid)>,
    Json(b): Json<TeamBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::TeamsManage)?;
    sqlx::query(
        "UPDATE teams SET name = COALESCE($3, name),
            max_vms = CASE WHEN $6 THEN NULL ELSE COALESCE($4, max_vms) END,
            max_agents = CASE WHEN $6 THEN NULL ELSE COALESCE($5, max_agents) END
         WHERE id = $2 AND org_id = $1",
    )
    .bind(org)
    .bind(team)
    .bind(b.name.as_deref().map(str::trim))
    .bind(b.max_vms)
    .bind(b.max_agents)
    .bind(b.clear_limits)
    .execute(&st.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_team(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, team)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::TeamsManage)?;
    sqlx::query("DELETE FROM teams WHERE id = $2 AND org_id = $1").bind(org).bind(team).execute(&st.db).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "team.delete", &team.to_string()).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn set_team_member(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, team, user)): Path<(Uuid, Uuid, Uuid)>,
    Json(b): Json<RoleBody>,
) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    if !a.can(Perm::TeamsManage) && a.teams.get(&team) != Some(&TeamRole::Maintainer) {
        return Err(forbidden());
    }
    if b.role != "maintainer" && b.role != "member" {
        return Err(bad("role must be maintainer or member"));
    }
    role_of(&st, org, user).await.map_err(|_| bad("user is not a member of this organization"))?;
    let (ok,): (bool,) = sqlx::query_as("SELECT EXISTS (SELECT 1 FROM teams WHERE id = $1 AND org_id = $2)")
        .bind(team)
        .bind(org)
        .fetch_one(&st.db)
        .await?;
    if !ok {
        return Err(AppError::NotFound("team".into()));
    }
    sqlx::query("INSERT INTO team_members (team_id, user_id, role) VALUES ($1,$2,$3) ON CONFLICT (team_id, user_id) DO UPDATE SET role = EXCLUDED.role")
        .bind(team)
        .bind(user)
        .bind(&b.role)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn remove_team_member(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, team, user)): Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    if !a.can(Perm::TeamsManage) && a.teams.get(&team) != Some(&TeamRole::Maintainer) && user != actor.user_id {
        return Err(forbidden());
    }
    sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND user_id = $2")
        .bind(team)
        .bind(user)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn overview(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    let teams: Vec<Uuid> = a.teams.keys().copied().collect();
    let (agents, vms_total, vms_running): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM agents WHERE org_id = $1 AND ($2 OR team_id IS NULL OR team_id = ANY($3))),
                (SELECT COUNT(*) FROM vms WHERE org_id = $1 AND ($4 OR team_id IS NULL OR team_id = ANY($3))),
                (SELECT COUNT(*) FROM vms WHERE org_id = $1 AND status = 'running' AND ($4 OR team_id IS NULL OR team_id = ANY($3)))",
    )
    .bind(org)
    .bind(a.all(Res::Agents))
    .bind(&teams)
    .bind(a.all(Res::Computers))
    .fetch_one(&st.db)
    .await?;
    let (runs_today, tokens_today): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(input_tokens + output_tokens), 0)::int8 FROM sessions WHERE org_id = $1 AND updated_at > now() - interval '1 day'",
    )
    .bind(org)
    .fetch_one(&st.db)
    .await?;
    let active: Vec<(Uuid, String, String, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT s.id, a.name, s.kind, s.title, s.status, s.updated_at FROM sessions s JOIN agents a ON a.id = s.agent_id
         WHERE s.org_id = $1 AND ($2 OR a.team_id IS NULL OR a.team_id = ANY($3))
         ORDER BY (s.status IN ('running','queued')) DESC, s.updated_at DESC LIMIT 12",
    )
    .bind(org)
    .bind(a.all(Res::Agents))
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let usage: Vec<(chrono::NaiveDate, i64)> = sqlx::query_as(
        "SELECT d::date, COALESCE((SELECT SUM(input_tokens + output_tokens) FROM sessions s WHERE s.org_id = $1 AND s.created_at::date = d::date), 0)::int8
         FROM generate_series(current_date - 6, current_date, interval '1 day') d ORDER BY d",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let nodes: Vec<(Uuid, String, String, Value, i64)> = sqlx::query_as(
        "SELECT n.id, n.name, n.status, n.capacity, (SELECT COUNT(*) FROM vms v WHERE v.node_id = n.id) FROM nodes n ORDER BY n.name",
    )
    .fetch_all(&st.db)
    .await?;
    let (nodes_online,) = (nodes.iter().filter(|n| n.2 == "online").count(),);
    Ok(Json(json!({
        "agents": agents, "vms_total": vms_total, "vms_running": vms_running,
        "nodes_total": nodes.len(), "nodes_online": nodes_online,
        "runs_today": runs_today, "tokens_today": tokens_today,
        "runs": active.into_iter().map(|(id, agent, kind, title, status, at)| json!({ "session_id": id, "agent": agent, "kind": kind, "title": title, "status": status, "updated_at": at })).collect::<Vec<_>>(),
        "usage": usage.into_iter().map(|(d, t)| json!({ "date": d, "tokens": t })).collect::<Vec<_>>(),
        "nodes": nodes.into_iter().map(|(id, name, status, cap, vms)| json!({ "id": id, "name": name, "status": status, "capacity": cap, "vm_count": vms })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct AuditQuery {
    before: Option<i64>,
    limit: Option<i64>,
}

pub async fn audit_log(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require(Perm::AuditView)?;
    let rows: Vec<(i64, String, String, String, String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        "SELECT id, actor_type, actor_name, action, target, source, created_at FROM audit_log
         WHERE org_id = $1 AND ($2::int8 IS NULL OR id < $2) ORDER BY id DESC LIMIT $3",
    )
    .bind(org)
    .bind(q.before)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, ty, name, action, target, source, at)| json!({ "id": id, "actor_type": ty, "actor": name, "action": action, "target": target, "source": source, "at": at }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct SessionsQuery {
    agent: Option<Uuid>,
    limit: Option<i64>,
    /// One session per agent: the caller's latest chat with it, or else its latest session.
    #[serde(default)]
    per_agent: bool,
}

/// Recent sessions across all agents the caller can see (the Chat sidebar).
pub async fn sessions(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<SessionsQuery>,
) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    let teams: Vec<Uuid> = a.teams.keys().copied().collect();
    type Row = (Uuid, Uuid, String, String, String, String, Option<String>, chrono::DateTime<chrono::Utc>, bool);
    let rows: Vec<Row> =
        sqlx::query_as(&format!(
            "SELECT * FROM (
               SELECT {distinct} s.id, a.id AS agent_id, a.name, s.kind, s.title, s.status, u.name AS by_name, s.updated_at, s.created_by IS NOT DISTINCT FROM $5 AS mine
               FROM sessions s JOIN agents a ON a.id = s.agent_id LEFT JOIN users u ON u.id = s.created_by
               WHERE s.org_id = $1 AND ($2 OR a.team_id IS NULL OR a.team_id = ANY($3))
                 AND ($4::uuid IS NULL OR a.id = $4)
                 AND (s.kind NOT IN ('chat', 'room', 'agent') OR s.created_by = $5 OR $7)
                 AND s.parent_session_id IS NULL AND s.kind <> 'eval' {chats}
                 AND EXISTS (SELECT 1 FROM messages m WHERE m.session_id = s.id)
               ORDER BY {order}
             ) x ORDER BY x.updated_at DESC LIMIT $6",
            distinct = if q.per_agent { "DISTINCT ON (a.id)" } else { "" },
            // The chat list opens an agent's conversation, never its sessions for chat rooms
            // or with other agents, which nobody writes in directly.
            chats = if q.per_agent { "AND s.kind NOT IN ('room', 'agent')" } else { "" },
            order = if q.per_agent {
                // The caller's conversation is written to in its latest session (by when
                // it was started, as the thread has it), even when an earlier one changed since.
                "a.id, (s.kind = 'chat' AND s.created_by = $5) DESC,
                 CASE WHEN s.kind = 'chat' AND s.created_by = $5 THEN s.created_at END DESC NULLS LAST, s.updated_at DESC"
            } else {
                "s.updated_at DESC"
            },
        ))
        .bind(org)
        .bind(a.all(Res::Agents))
        .bind(&teams)
        .bind(q.agent)
        .bind(actor.user_id)
        .bind(q.limit.unwrap_or(100).clamp(1, 500))
        // Other people's chats: owners and admins only.
        .bind(a.is_admin())
        .fetch_all(&st.db)
        .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, aid, an, kind, title, status, by, at, mine)| json!({
            "id": id, "agent_id": aid, "agent": an, "kind": kind, "title": title, "status": status, "created_by": by, "updated_at": at,
            "mine": mine,
        }))
        .collect::<Vec<_>>())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn org_names() {
        assert_eq!(org_name("  Acme 연구소 ").ok(), Some("Acme 연구소"));
        assert!(org_name(" \t ").is_err());
        // Characters, not bytes: Hangul takes three bytes each.
        assert!(org_name(&"가".repeat(100)).is_ok() && org_name(&"가".repeat(101)).is_err());
    }
}
