//! Organization / team access control. One entry point per request: [`org_access`].
//!
//! * Org owner/admin: everything in the org.
//! * Team maintainer: manage the team's resources.
//! * Team member: use/view the team's resources, create resources in the team, and
//!   manage what they created.
//! * Org member: view/use org-wide resources (no team).
use crate::{
    auth::Actor,
    error::{forbidden, ApiResult},
};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OrgRole {
    Member,
    Admin,
    Owner,
}

impl OrgRole {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "member" => Some(Self::Member),
            "admin" => Some(Self::Admin),
            "owner" => Some(Self::Owner),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRole {
    Member,
    Maintainer,
}

#[derive(Debug, Clone)]
pub struct Access {
    pub org_id: Uuid,
    pub user_id: Uuid,
    pub role: OrgRole,
    pub teams: HashMap<Uuid, TeamRole>,
}

pub async fn org_access(db: &sqlx::PgPool, actor: &Actor, org_id: Uuid) -> ApiResult<Access> {
    if let Some(k) = &actor.key {
        if k.org_id != org_id {
            return Err(forbidden());
        }
    }
    let role: Option<(String,)> = sqlx::query_as("SELECT role FROM org_members WHERE org_id = $1 AND user_id = $2")
        .bind(org_id)
        .bind(actor.user_id)
        .fetch_optional(db)
        .await?;
    let role = role.and_then(|(r,)| OrgRole::parse(&r)).ok_or_else(forbidden)?;
    let teams: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT tm.team_id, tm.role FROM team_members tm JOIN teams t ON t.id = tm.team_id WHERE t.org_id = $1 AND tm.user_id = $2",
    )
    .bind(org_id)
    .bind(actor.user_id)
    .fetch_all(db)
    .await?;
    Ok(Access {
        org_id,
        user_id: actor.user_id,
        role,
        teams: teams
            .into_iter()
            .map(|(t, r)| (t, if r == "maintainer" { TeamRole::Maintainer } else { TeamRole::Member }))
            .collect(),
    })
}

impl Access {
    pub fn is_admin(&self) -> bool {
        self.role >= OrgRole::Admin
    }

    pub fn require_admin(&self) -> ApiResult<()> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(forbidden())
        }
    }

    pub fn can_view(&self, team: Option<Uuid>) -> bool {
        self.is_admin() || team.is_none_or(|t| self.teams.contains_key(&t))
    }

    pub fn can_manage(&self, team: Option<Uuid>, created_by: Option<Uuid>) -> bool {
        if self.is_admin() {
            return true;
        }
        if let Some(t) = team {
            if self.teams.get(&t) == Some(&TeamRole::Maintainer) {
                return true;
            }
        }
        created_by == Some(self.user_id) && self.can_view(team)
    }

    pub fn can_create(&self, team: Option<Uuid>) -> bool {
        match team {
            None => self.is_admin(),
            Some(t) => self.is_admin() || self.teams.contains_key(&t),
        }
    }

    pub fn require_view(&self, team: Option<Uuid>) -> ApiResult<()> {
        if self.can_view(team) {
            Ok(())
        } else {
            Err(forbidden())
        }
    }

    pub fn require_manage(&self, team: Option<Uuid>, created_by: Option<Uuid>) -> ApiResult<()> {
        if self.can_manage(team, created_by) {
            Ok(())
        } else {
            Err(forbidden())
        }
    }

    pub fn require_create(&self, team: Option<Uuid>) -> ApiResult<()> {
        if self.can_create(team) {
            Ok(())
        } else {
            Err(forbidden())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(role: OrgRole, teams: &[(Uuid, TeamRole)]) -> Access {
        Access { org_id: Uuid::nil(), user_id: Uuid::from_u128(1), role, teams: teams.iter().cloned().collect() }
    }

    #[test]
    fn matrix() {
        let (ta, tb) = (Uuid::from_u128(10), Uuid::from_u128(11));
        let me = Some(Uuid::from_u128(1));
        let other = Some(Uuid::from_u128(2));
        let admin = access(OrgRole::Admin, &[]);
        let maint = access(OrgRole::Member, &[(ta, TeamRole::Maintainer)]);
        let member = access(OrgRole::Member, &[(ta, TeamRole::Member)]);

        // Admin: everything.
        assert!(admin.can_view(Some(tb)) && admin.can_manage(Some(tb), other) && admin.can_create(None));
        // Maintainer: manage own team, nothing in other teams.
        assert!(maint.can_manage(Some(ta), other));
        assert!(!maint.can_view(Some(tb)) && !maint.can_manage(Some(tb), other));
        // Member: view + create in own team, manage only own resources.
        assert!(member.can_view(Some(ta)) && member.can_create(Some(ta)));
        assert!(member.can_manage(Some(ta), me) && !member.can_manage(Some(ta), other));
        assert!(!member.can_create(None) && !member.can_create(Some(tb)));
        // Org-wide resources: everyone views, only admins manage (or their creator).
        assert!(member.can_view(None) && !member.can_manage(None, other));
    }
}
