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

/// A role someone has or is about to get: a built-in one, or one of the organization's.
#[derive(Debug)]
pub struct Given {
    pub role: OrgRole,
    pub role_id: Option<Uuid>,
    /// The role's own name; None for the built-in ones.
    pub name: Option<String>,
    pub perms: Perms,
}

impl Given {
    pub fn new(role: &str, custom: Option<(Uuid, String, Vec<String>)>) -> Self {
        let role = OrgRole::parse(role).unwrap_or(OrgRole::Member);
        let perms = Perms::for_member(role, custom.as_ref().map(|c| c.2.as_slice()));
        let (role_id, name) = custom.map(|c| (c.0, c.1)).unzip();
        Given { role, role_id, name, perms }
    }

    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(self.role.as_str())
    }
}

/// The role a request asks for: `role`, or one of the organization's own by `role_id`.
pub async fn asked(st: &AppState, org: Uuid, role: &str, role_id: Option<Uuid>) -> ApiResult<Given> {
    let base = OrgRole::parse(role).ok_or_else(|| bad("role must be owner, admin or member"))?;
    let Some(id) = role_id else { return Ok(Given::new(role, None)) };
    if base != OrgRole::Member {
        return Err(bad("a role of the organization's own goes with role member"));
    }
    let r: (Uuid, String, Vec<String>) =
        sqlx::query_as("SELECT id, name, permissions FROM org_roles WHERE id = $1 AND org_id = $2")
            .bind(id)
            .bind(org)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| bad("unknown role"))?;
    Ok(Given::new(role, Some(r)))
}

/// `GET /api/orgs/{org}/roles`: every permission there is, and the roles, built-in ones
/// first. `assignable`: whether the caller may give the role to someone.
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let counts: Vec<(String, i64)> =
        sqlx::query_as("SELECT role, COUNT(*) FROM org_members WHERE org_id = $1 AND role_id IS NULL GROUP BY role")
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    let own: Vec<(Uuid, String, String, Vec<String>, i64, i64)> = sqlx::query_as(
        "SELECT r.id, r.name, r.description, r.permissions,
                (SELECT COUNT(*) FROM org_members m WHERE m.org_id = r.org_id AND m.role_id = r.id),
                (SELECT COUNT(*) FROM org_invites i WHERE i.org_id = r.org_id AND i.role_id = r.id AND i.expires_at > now())
         FROM org_roles r WHERE r.org_id = $1 ORDER BY lower(r.name)",
    )
    .bind(org)
    .fetch_all(&st.db)
    .await?;
    let mut roles: Vec<Value> = [OrgRole::Owner, OrgRole::Admin, OrgRole::Member]
        .into_iter()
        .map(|role| {
            let perms = Perms::for_member(role, None);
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
            "permissions": perms.names(), "assignable": acc.may_assign(OrgRole::Member, perms),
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
    sqlx::query("DELETE FROM org_invites WHERE org_id = $1 AND role_id = $2 AND expires_at <= now()")
        .bind(org)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let (members, invites): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM org_members WHERE org_id = $1 AND role_id = $2),
                (SELECT COUNT(*) FROM org_invites WHERE org_id = $1 AND role_id = $2)",
    )
    .bind(org)
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if members + invites > 0 {
        return Err(AppError::Conflict(format!(
            "{members} members and {invites} invitations have this role; give them another one first"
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
    fn labels() {
        assert_eq!(Given::new("admin", None).label(), "admin");
        let g = Given::new("member", Some((Uuid::nil(), "Ops".into(), vec!["audit.view".into()])));
        assert_eq!((g.label(), g.perms.names()), ("Ops", vec!["audit.view"]));
    }
}
