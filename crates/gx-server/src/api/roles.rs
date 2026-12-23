//! The roles an organization makes for itself. Owners and admins define them; whoever
//! manages members gives them to people (see `orgs::set_role`).
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::{org_access, Access, OrgRole, Perm, Perms},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

/// One of the organization's own roles, as [`MEMBER_ROLES`] and [`INVITE_ROLES`] give them.
#[derive(Debug, Clone, Deserialize)]
pub struct Own {
    id: Uuid,
    name: String,
    permissions: Vec<String>,
}

/// A member's (`m`) or an invitation's (`i`) own roles, as JSON for [`Cols`].
pub const MEMBER_ROLES: &str = "(SELECT COALESCE(json_agg(json_build_object('id', r.id, 'name', r.name, 'permissions', r.permissions) ORDER BY lower(r.name)), '[]')
        FROM org_member_roles x JOIN org_roles r ON r.id = x.role_id WHERE x.org_id = m.org_id AND x.user_id = m.user_id) AS own";
pub const INVITE_ROLES: &str = "(SELECT COALESCE(json_agg(json_build_object('id', r.id, 'name', r.name, 'permissions', r.permissions) ORDER BY lower(r.name)), '[]')
        FROM org_invite_roles x JOIN org_roles r ON r.id = x.role_id WHERE x.invite_id = i.id) AS own";

/// `role`, `plain` and `own` of a member or an invitation.
#[derive(sqlx::FromRow)]
pub struct Cols {
    role: String,
    plain: bool,
    own: sqlx::types::Json<Vec<Own>>,
}

impl Cols {
    pub fn given(self) -> Given {
        Given::new(OrgRole::parse(&self.role).unwrap_or(OrgRole::Member), self.plain, self.own.0)
    }
}

/// The roles someone has or is about to get: owner or admin, or else any of the
/// organization's own and the plain member role.
#[derive(Debug)]
pub struct Given {
    pub role: OrgRole,
    /// Has the plain member role. Always so without another role.
    pub plain: bool,
    own: Vec<Own>,
    pub perms: Perms,
}

impl Given {
    fn new(role: OrgRole, plain: bool, own: Vec<Own>) -> Self {
        let own = if role == OrgRole::Member { own } else { vec![] };
        let plain = plain || own.is_empty();
        let names: Vec<String> = own.iter().flat_map(|o| o.permissions.clone()).collect();
        Given { role, plain, perms: Perms::for_member(role, plain, &names), own }
    }

    pub fn ids(&self) -> Vec<Uuid> {
        self.own.iter().map(|o| o.id).collect()
    }

    /// `(id, name)` of each role; for the built-in ones both are the role.
    fn each(&self) -> Vec<(String, &str)> {
        let builtin = (self.role != OrgRole::Member || self.plain).then(|| self.role.as_str());
        let builtin = builtin.into_iter().map(|r| (r.to_string(), r));
        builtin.chain(self.own.iter().map(|o| (o.id.to_string(), o.name.as_str()))).collect()
    }

    pub fn json(&self) -> Value {
        json!(self.each().into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>())
    }

    pub fn label(&self) -> String {
        self.each().iter().map(|r| r.1).collect::<Vec<_>>().join(", ")
    }

    /// Give a member these roles in place of the ones they have.
    pub async fn store(&self, tx: &mut sqlx::PgConnection, org: Uuid, user: Uuid) -> ApiResult<()> {
        sqlx::query("UPDATE org_members SET role = $3, plain = $4 WHERE org_id = $1 AND user_id = $2")
            .bind(org)
            .bind(user)
            .bind(self.role.as_str())
            .bind(self.plain)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM org_member_roles WHERE org_id = $1 AND user_id = $2")
            .bind(org)
            .bind(user)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO org_member_roles (org_id, user_id, role_id) SELECT $1, $2, unnest($3::uuid[])")
            .bind(org)
            .bind(user)
            .bind(self.ids())
            .execute(&mut *tx)
            .await?;
        Ok(())
    }
}

/// The roles a request asks for: `roles`, ids as the role list has them, or a single
/// built-in `role`, as older clients send it.
pub async fn asked(st: &AppState, org: Uuid, role: Option<&str>, roles: Option<&[String]>) -> ApiResult<Given> {
    let one = [role.unwrap_or("member").to_string()];
    let (mut builtin, mut ids): (Vec<OrgRole>, Vec<Uuid>) = (vec![], vec![]);
    for r in roles.unwrap_or(&one) {
        match (OrgRole::parse(r), Uuid::parse_str(r)) {
            (Some(b), _) => builtin.push(b),
            (_, Ok(id)) => ids.push(id),
            _ => return Err(bad("role must be owner, admin or member, or one of the organization's own")),
        }
    }
    ids.sort();
    ids.dedup();
    let top = builtin.iter().copied().max();
    if top.is_none() && ids.is_empty() {
        return Err(bad("choose at least one role"));
    }
    if top.is_some_and(|r| r >= OrgRole::Admin) && (builtin.len() > 1 || !ids.is_empty()) {
        return Err(bad("owners and admins have every permission already; choose no other role with it"));
    }
    let own: Vec<(Uuid, String, Vec<String>)> = sqlx::query_as(
        "SELECT id, name, permissions FROM org_roles WHERE org_id = $1 AND id = ANY($2) ORDER BY lower(name)",
    )
    .bind(org)
    .bind(&ids)
    .fetch_all(&st.db)
    .await?;
    if own.len() != ids.len() {
        return Err(bad("unknown role"));
    }
    let own = own.into_iter().map(|(id, name, permissions)| Own { id, name, permissions }).collect();
    Ok(Given::new(top.unwrap_or(OrgRole::Member), top.is_some(), own))
}

/// The roles that open agents the person may not use themselves. They cannot give those:
/// it would let them into the agents by giving the role to themselves.
pub async fn opening_more(st: &AppState, acc: &Access) -> ApiResult<Vec<Uuid>> {
    let rows: Vec<(Uuid, Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT x.role_id, a.id, a.team_id, a.created_by FROM agent_access x JOIN agents a ON a.id = x.agent_id
         WHERE x.org_id = $1 AND x.role_id IS NOT NULL AND a.restricted",
    )
    .bind(acc.org_id)
    .fetch_all(&st.db)
    .await?;
    Ok(rows.into_iter().filter(|r| !acc.can_use(r.1, r.2, r.3)).map(|r| r.0).collect())
}

/// Whether the person may give someone these roles, who has `had` already.
pub async fn check_give(st: &AppState, acc: &Access, given: &Given, had: &[Uuid]) -> ApiResult<()> {
    acc.require_assign(given.role, given.perms)?;
    let more = opening_more(st, acc).await?;
    if given.ids().iter().any(|id| !had.contains(id) && more.contains(id)) {
        return Err(AppError::Forbidden("that role opens an agent you cannot use yourself".into()));
    }
    Ok(())
}

/// `GET /api/orgs/{org}/roles`: every permission there is, and the roles, built-in ones
/// first. `assignable`: whether the caller may give the role to someone.
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT role, COUNT(*) FROM org_members WHERE org_id = $1 AND (role <> 'member' OR plain) GROUP BY role",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let own: Vec<(Uuid, String, String, Vec<String>, i64, i64)> = sqlx::query_as(
        "SELECT r.id, r.name, r.description, r.permissions,
                (SELECT COUNT(*) FROM org_member_roles m WHERE m.org_id = r.org_id AND m.role_id = r.id),
                (SELECT COUNT(*) FROM org_invite_roles x JOIN org_invites i ON i.id = x.invite_id
                 WHERE x.org_id = r.org_id AND x.role_id = r.id AND i.expires_at > now())
         FROM org_roles r WHERE r.org_id = $1 ORDER BY lower(r.name)",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let more = opening_more(&st, &acc).await?;
    let mut roles: Vec<Value> = [OrgRole::Owner, OrgRole::Admin, OrgRole::Member]
        .into_iter()
        .map(|role| {
            let perms = Perms::for_member(role, true, &[]);
            json!({
                "id": role.as_str(), "builtin": true, "name": role.as_str(), "description": "",
                "permissions": perms.names(), "assignable": acc.may_assign(role, perms),
                "member_count": counts.iter().find(|c| c.0 == role.as_str()).map_or(0, |c| c.1), "invite_count": 0,
            })
        })
        .collect();
    roles.extend(own.into_iter().map(|(id, name, description, permissions, members, invites)| {
        let perms = Perms::from_names(&permissions);
        json!({
            "id": id, "builtin": false, "name": name, "description": description,
            "permissions": perms.names(), "assignable": acc.may_assign(OrgRole::Member, perms) && !more.contains(&id),
            "member_count": members, "invite_count": invites,
        })
    }));
    Ok(Json(json!({ "permissions": Perm::ALL.map(|p| p.1), "can_edit": acc.is_admin(), "roles": roles })))
}

#[derive(Deserialize)]
pub struct Body {
    name: Option<String>,
    description: Option<String>,
    permissions: Option<Vec<String>>,
}

fn clean_name(name: &str) -> ApiResult<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(bad("a role's name is 1 to 40 characters"));
    }
    if OrgRole::parse(&name.to_lowercase()).is_some() {
        return Err(bad("owner, admin and member are built-in roles; choose another name"));
    }
    Ok(name)
}

fn clean_description(d: &str) -> ApiResult<&str> {
    let d = d.trim();
    if d.chars().count() > 200 {
        return Err(bad("the description is too long (200 characters at most)"));
    }
    Ok(d)
}

fn clean_permissions(names: &[String]) -> ApiResult<Vec<&'static str>> {
    let perms = names
        .iter()
        .map(|n| Perm::parse(n).ok_or_else(|| bad(format!("unknown permission {n}"))))
        .collect::<ApiResult<Vec<_>>>()?;
    Ok(Perms::of(perms).names())
}

fn name_taken(e: sqlx::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("a role with this name already exists".into()),
        o => o,
    }
}

async fn editor(st: &AppState, actor: &Actor, org: Uuid) -> ApiResult<Access> {
    let acc = org_access(&st.db, actor, org).await?;
    acc.require_admin()?;
    Ok(acc)
}

/// What the audit log says of a role: its name and what it allows.
fn line(name: &str, perms: &[impl AsRef<str>]) -> String {
    let perms: Vec<&str> = perms.iter().map(AsRef::as_ref).collect();
    format!("{name} · {}", if perms.is_empty() { "no permissions".into() } else { perms.join(", ") })
}

/// `POST /api/orgs/{org}/roles`
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    editor(&st, &actor, org).await?;
    let name = clean_name(b.name.as_deref().unwrap_or(""))?;
    let description = clean_description(b.description.as_deref().unwrap_or(""))?;
    let perms = clean_permissions(b.permissions.as_deref().unwrap_or_default())?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO org_roles (id, org_id, name, description, permissions) VALUES ($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(org)
        .bind(name)
        .bind(description)
        .bind(&perms)
        .execute(&st.db)
        .await
        .map_err(name_taken)?;
    audit::record(&st.db, Some(org), By::User(&actor), "role.create", &line(name, &perms)).await;
    Ok(Json(json!({ "id": id })))
}

/// `PATCH /api/orgs/{org}/roles/{id}`: what the body leaves out stays. People who have
/// the role get the change with their next request.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, id)): Path<(Uuid, Uuid)>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    editor(&st, &actor, org).await?;
    let name = b.name.as_deref().map(clean_name).transpose()?;
    let description = b.description.as_deref().map(clean_description).transpose()?;
    let perms = b.permissions.as_deref().map(clean_permissions).transpose()?;
    let (name, perms): (String, Vec<String>) = sqlx::query_as(
        "UPDATE org_roles SET name = COALESCE($3, name), description = COALESCE($4, description),
             permissions = COALESCE($5, permissions), updated_at = now()
         WHERE id = $2 AND org_id = $1 RETURNING name, permissions",
    )
    .bind(org)
    .bind(id)
    .bind(name)
    .bind(description)
    .bind(perms)
    .fetch_optional(&st.db)
    .await
    .map_err(name_taken)?
    .ok_or_else(|| AppError::NotFound("role".into()))?;
    audit::record(&st.db, Some(org), By::User(&actor), "role.update", &line(&name, &perms)).await;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /api/orgs/{org}/roles/{id}`: only a role nobody has, so that deleting one
/// never changes what someone may do.
pub async fn delete(
    State(st): State<AppState>,
    actor: Actor,
    Path((org, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    editor(&st, &actor, org).await?;
    let mut tx = st.db.begin().await?;
    // Locked, so nobody gets the role meanwhile.
    let (name,): (String,) = sqlx::query_as("SELECT name FROM org_roles WHERE id = $2 AND org_id = $1 FOR UPDATE")
        .bind(org)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("role".into()))?;
    sqlx::query(
        "DELETE FROM org_invites i USING org_invite_roles x
         WHERE x.invite_id = i.id AND x.org_id = $1 AND x.role_id = $2 AND i.expires_at <= now()",
    )
    .bind(org)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    let (members, invites): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM org_member_roles WHERE org_id = $1 AND role_id = $2),
                (SELECT COUNT(*) FROM org_invite_roles WHERE org_id = $1 AND role_id = $2)",
    )
    .bind(org)
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if members + invites > 0 {
        return Err(AppError::Conflict(format!(
            "{members} members and {invites} invitations have this role; take it from them first"
        )));
    }
    sqlx::query("DELETE FROM org_roles WHERE id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&st.db, Some(org), By::User(&actor), "role.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_permissions() {
        assert_eq!(clean_name("  운영팀 ").ok(), Some("운영팀"));
        assert!(clean_name("").is_err() && clean_name("Admin").is_err() && clean_name(&"x".repeat(41)).is_err());
        let p = |n: &[&str]| clean_permissions(&n.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        // Managing brings creating along, and each is there once.
        assert_eq!(p(&["agents.manage", "agents.manage"]).ok(), Some(vec!["agents.create", "agents.manage"]));
        assert!(p(&["agents.fly"]).is_err());
    }

    #[test]
    fn several_roles() {
        let own = |n: &str, p: &str| Own { id: Uuid::new_v4(), name: n.into(), permissions: vec![p.into()] };
        assert_eq!(Given::new(OrgRole::Admin, false, vec![own("x", "audit.view")]).label(), "admin");
        let g = Given::new(OrgRole::Member, false, vec![own("Audit", "audit.view"), own("Ops", "agents.manage")]);
        assert_eq!((g.label().as_str(), g.ids().len()), ("Audit, Ops", 2));
        assert_eq!(g.perms.names(), ["audit.view", "agents.create", "agents.manage"]);
        let g = Given::new(OrgRole::Member, true, vec![own("Audit", "audit.view")]);
        assert_eq!(g.label(), "member, Audit");
        assert!(g.perms.covers(Perms::member()));
        // Without any role someone is a plain member.
        assert_eq!(Given::new(OrgRole::Member, false, vec![]).label(), "member");
    }
}
