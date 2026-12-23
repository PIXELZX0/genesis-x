//! Organization / team access control. One entry point per request: [`org_access`].
//!
//! * Org owner/admin: everything in the org, and the only ones who define roles.
//! * Everyone else has permissions ([`Perm`]): a plain member the usual ones
//!   ([`Perms::member`]), someone with roles of the organization's own what those roles
//!   allow together, and the usual ones only when they are a plain member as well.
//! * Agents, computers, storage and the vault ([`Res`]) have two permissions each:
//!   `create` in one's own teams, and `manage` for all of them in the org, whatever the team.
//! * Team maintainer: manage the team's resources.
//! * Team member: use/view the team's resources, create resources in the team, and
//!   manage what they created.
//! * Org member: view/use org-wide resources (no team).
//! * An agent can be restricted to chosen people and roles. Those lists then say who
//!   uses it instead of its team; whoever manages it always can ([`Access::can_use`]).
use crate::{
    auth::Actor,
    error::{forbidden, ApiResult, AppError},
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Admin => "admin",
            Self::Owner => "owner",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRole {
    Member,
    Maintainer,
}

/// What a role can allow. The names are stored in `org_roles.permissions` and shown by
/// the panel (`perm.*` in its strings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perm {
    /// Rename the organization.
    OrgManage,
    /// Invite and remove people, and give them roles no stronger than one's own.
    MembersManage,
    /// Make, change and delete teams, and choose who is in them.
    TeamsManage,
    AuditView,
    /// Model providers, embeddings and speech.
    ProvidersManage,
    /// Mail servers and mail hosts.
    EmailManage,
    /// Plugin repositories, and plugins for the whole organization.
    PluginsManage,
    /// Write skills, and change anyone's.
    SkillsManage,
    /// Make API keys of one's own.
    KeysCreate,
    /// See and revoke everyone's API keys.
    KeysManage,
    AgentsCreate,
    AgentsManage,
    ComputersCreate,
    ComputersManage,
    StorageCreate,
    StorageManage,
    VaultCreate,
    VaultManage,
}

impl Perm {
    pub const ALL: [(Perm, &'static str); 18] = [
        (Perm::OrgManage, "org.manage"),
        (Perm::MembersManage, "members.manage"),
        (Perm::TeamsManage, "teams.manage"),
        (Perm::AuditView, "audit.view"),
        (Perm::ProvidersManage, "providers.manage"),
        (Perm::EmailManage, "email.manage"),
        (Perm::PluginsManage, "plugins.manage"),
        (Perm::SkillsManage, "skills.manage"),
        (Perm::KeysCreate, "keys.create"),
        (Perm::KeysManage, "keys.manage"),
        (Perm::AgentsCreate, "agents.create"),
        (Perm::AgentsManage, "agents.manage"),
        (Perm::ComputersCreate, "computers.create"),
        (Perm::ComputersManage, "computers.manage"),
        (Perm::StorageCreate, "storage.create"),
        (Perm::StorageManage, "storage.manage"),
        (Perm::VaultCreate, "vault.create"),
        (Perm::VaultManage, "vault.manage"),
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().find(|p| p.1 == s).map(|p| p.0)
    }
}

/// The resources that belong to a team or to the whole organization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Res {
    /// Agents, and what is theirs: automation, accounts, approvals, evals, hooks.
    Agents,
    Computers,
    Storage,
    Vault,
}

impl Res {
    const ALL: [Res; 4] = [Res::Agents, Res::Computers, Res::Storage, Res::Vault];

    fn create(self) -> Perm {
        match self {
            Res::Agents => Perm::AgentsCreate,
            Res::Computers => Perm::ComputersCreate,
            Res::Storage => Perm::StorageCreate,
            Res::Vault => Perm::VaultCreate,
        }
    }

    fn manage(self) -> Perm {
        match self {
            Res::Agents => Perm::AgentsManage,
            Res::Computers => Perm::ComputersManage,
            Res::Storage => Perm::StorageManage,
            Res::Vault => Perm::VaultManage,
        }
    }
}

/// A set of permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Perms(u32);

impl Perms {
    /// Managing all of a resource includes creating it, so the one never comes without
    /// the other.
    pub fn of(perms: impl IntoIterator<Item = Perm>) -> Self {
        let mut s = perms.into_iter().fold(0, |s, p| s | 1 << p as u32);
        for r in Res::ALL {
            if s & 1 << r.manage() as u32 != 0 {
                s |= 1 << r.create() as u32;
            }
        }
        Perms(s)
    }

    pub fn all() -> Self {
        Self::of(Perm::ALL.map(|p| p.0))
    }

    /// What someone has without a role: their teams' resources and their own API keys.
    pub fn member() -> Self {
        Self::of(Res::ALL.map(Res::create).into_iter().chain([Perm::KeysCreate]))
    }

    /// From a role's stored names. One this version does not know gives nothing.
    pub fn from_names(names: &[String]) -> Self {
        Self::of(names.iter().filter_map(|n| Perm::parse(n)))
    }

    pub fn names(self) -> Vec<&'static str> {
        Perm::ALL.iter().filter(|p| self.has(p.0)).map(|p| p.1).collect()
    }

    pub fn has(self, p: Perm) -> bool {
        self.0 & 1 << p as u32 != 0
    }

    /// Whether `other` allows nothing this does not.
    pub fn covers(self, other: Perms) -> bool {
        other.0 & !self.0 == 0
    }

    /// What an org member may do: owners and admins everything, others what their roles
    /// (`names`) allow, with a member's usual permissions when they are `plain` too.
    pub fn for_member(role: OrgRole, plain: bool, names: &[String]) -> Self {
        if role >= OrgRole::Admin {
            return Self::all();
        }
        let own = Self::from_names(names);
        Perms(own.0 | if plain { Self::member().0 } else { 0 })
    }
}

#[derive(Debug, Clone)]
pub struct Access {
    pub org_id: Uuid,
    pub user_id: Uuid,
    pub role: OrgRole,
    pub perms: Perms,
    pub teams: HashMap<Uuid, TeamRole>,
    /// The restricted agents of the organization, and whether the person or one of their
    /// roles is on the agent's list.
    pub restricted: HashMap<Uuid, bool>,
}

pub async fn org_access(db: &sqlx::PgPool, actor: &Actor, org_id: Uuid) -> ApiResult<Access> {
    if let Some(k) = &actor.key {
        if k.org_id != org_id {
            return Err(forbidden());
        }
    }
    access_of(db, org_id, actor.user_id).await
}

/// What a person may do in an organization, for work done on their behalf without a
/// request of theirs (a message in a chat waking an agent).
pub async fn access_of(db: &sqlx::PgPool, org_id: Uuid, user_id: Uuid) -> ApiResult<Access> {
    let row: Option<(String, bool, Vec<String>)> = sqlx::query_as(
        "SELECT m.role, m.plain, ARRAY(SELECT DISTINCT unnest(r.permissions) FROM org_member_roles mr
                JOIN org_roles r ON r.id = mr.role_id WHERE mr.org_id = m.org_id AND mr.user_id = m.user_id)
         FROM org_members m WHERE m.org_id = $1 AND m.user_id = $2",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    let (role, plain, names) = row.ok_or_else(forbidden)?;
    let role = OrgRole::parse(&role).ok_or_else(forbidden)?;
    let teams: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT tm.team_id, tm.role FROM team_members tm JOIN teams t ON t.id = tm.team_id WHERE t.org_id = $1 AND tm.user_id = $2",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_all(db)
    .await?;
    let restricted: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT a.id, EXISTS (SELECT 1 FROM agent_access x WHERE x.agent_id = a.id AND (x.user_id = $2
                OR x.role_id IN (SELECT role_id FROM org_member_roles WHERE org_id = $1 AND user_id = $2)))
         FROM agents a WHERE a.org_id = $1 AND a.restricted",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(Access {
        org_id,
        user_id,
        role,
        perms: Perms::for_member(role, plain, &names),
        restricted: restricted.into_iter().collect(),
        teams: teams
            .into_iter()
            .map(|(t, r)| (t, if r == "maintainer" { TeamRole::Maintainer } else { TeamRole::Member }))
            .collect(),
    })
}

fn check(ok: bool) -> ApiResult<()> {
    if ok {
        Ok(())
    } else {
        Err(forbidden())
    }
}

impl Access {
    /// Owners and admins. For what no role can give: defining roles, and reading other
    /// people's chats and private artifacts.
    pub fn is_admin(&self) -> bool {
        self.role >= OrgRole::Admin
    }

    pub fn require_admin(&self) -> ApiResult<()> {
        check(self.is_admin())
    }

    pub fn can(&self, p: Perm) -> bool {
        self.perms.has(p)
    }

    pub fn require(&self, p: Perm) -> ApiResult<()> {
        check(self.can(p))
    }

    /// Whether the person manages every one of these in the org, whatever its team.
    pub fn all(&self, res: Res) -> bool {
        self.can(res.manage())
    }

    pub fn can_view(&self, res: Res, team: Option<Uuid>) -> bool {
        self.all(res) || team.is_none_or(|t| self.teams.contains_key(&t))
    }

    pub fn can_manage(&self, res: Res, team: Option<Uuid>, created_by: Option<Uuid>) -> bool {
        if self.all(res) {
            return true;
        }
        if let Some(t) = team {
            if self.teams.get(&t) == Some(&TeamRole::Maintainer) {
                return true;
            }
        }
        created_by == Some(self.user_id) && self.can_view(res, team)
    }

    /// Whether the person may use this agent: chat with it and see what it does.
    pub fn can_use(&self, agent: Uuid, team: Option<Uuid>, created_by: Option<Uuid>) -> bool {
        match self.restricted.get(&agent) {
            None => self.can_view(Res::Agents, team),
            Some(listed) => *listed || self.can_manage(Res::Agents, team, created_by),
        }
    }

    /// The organization's agents the person may use, for lists.
    pub async fn usable_agents(&self, db: &sqlx::PgPool) -> ApiResult<Vec<Uuid>> {
        let all: Vec<(Uuid, Option<Uuid>, Option<Uuid>)> =
            sqlx::query_as("SELECT id, team_id, created_by FROM agents WHERE org_id = $1")
                .bind(self.org_id)
                .fetch_all(db)
                .await?;
        Ok(all.into_iter().filter(|a| self.can_use(a.0, a.1, a.2)).map(|a| a.0).collect())
    }

    pub fn can_create(&self, res: Res, team: Option<Uuid>) -> bool {
        self.all(res) || (self.can(res.create()) && team.is_some_and(|t| self.teams.contains_key(&t)))
    }

    pub fn require_view(&self, res: Res, team: Option<Uuid>) -> ApiResult<()> {
        check(self.can_view(res, team))
    }

    pub fn require_manage(&self, res: Res, team: Option<Uuid>, created_by: Option<Uuid>) -> ApiResult<()> {
        check(self.can_manage(res, team, created_by))
    }

    pub fn require_create(&self, res: Res, team: Option<Uuid>) -> ApiResult<()> {
        check(self.can_create(res, team))
    }

    /// Whether the person may give someone this role, or change or remove someone who has
    /// it: nobody hands out, or takes from others, more than they have themselves.
    pub fn may_assign(&self, role: OrgRole, perms: Perms) -> bool {
        self.can(Perm::MembersManage)
            && match role {
                OrgRole::Owner => self.role == OrgRole::Owner,
                OrgRole::Admin => self.is_admin(),
                OrgRole::Member => self.perms.covers(perms),
            }
    }

    pub fn require_assign(&self, role: OrgRole, perms: Perms) -> ApiResult<()> {
        self.require(Perm::MembersManage)?;
        if self.may_assign(role, perms) {
            return Ok(());
        }
        Err(AppError::Forbidden(match role {
            OrgRole::Owner => "only owners can change owners".into(),
            OrgRole::Admin => "only owners and admins can change admins".into(),
            OrgRole::Member => "that role allows more than your own does".into(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(role: OrgRole, perms: Perms, teams: &[(Uuid, TeamRole)]) -> Access {
        Access {
            org_id: Uuid::nil(),
            user_id: Uuid::from_u128(1),
            role,
            perms,
            teams: teams.iter().cloned().collect(),
            restricted: HashMap::new(),
        }
    }

    fn access(role: OrgRole, teams: &[(Uuid, TeamRole)]) -> Access {
        with(role, Perms::for_member(role, true, &[]), teams)
    }

    #[test]
    fn matrix() {
        let (ta, tb) = (Uuid::from_u128(10), Uuid::from_u128(11));
        let me = Some(Uuid::from_u128(1));
        let other = Some(Uuid::from_u128(2));
        let admin = access(OrgRole::Admin, &[]);
        let maint = access(OrgRole::Member, &[(ta, TeamRole::Maintainer)]);
        let member = access(OrgRole::Member, &[(ta, TeamRole::Member)]);

        for r in Res::ALL {
            // Admin: everything.
            assert!(admin.can_view(r, Some(tb)) && admin.can_manage(r, Some(tb), other) && admin.can_create(r, None));
            // Maintainer: manage own team, nothing in other teams.
            assert!(maint.can_manage(r, Some(ta), other));
            assert!(!maint.can_view(r, Some(tb)) && !maint.can_manage(r, Some(tb), other));
            // Member: view + create in own team, manage only own resources.
            assert!(member.can_view(r, Some(ta)) && member.can_create(r, Some(ta)));
            assert!(member.can_manage(r, Some(ta), me) && !member.can_manage(r, Some(ta), other));
            assert!(!member.can_create(r, None) && !member.can_create(r, Some(tb)));
            // Org-wide resources: everyone views, only admins manage (or their creator).
            assert!(member.can_view(r, None) && !member.can_manage(r, None, other));
        }
        // A member has none of the organization's settings, an admin all of them.
        for (p, name) in Perm::ALL {
            assert!(admin.can(p), "{name}");
            assert_eq!(member.can(p), name.ends_with(".create"), "{name}");
        }
    }

    #[test]
    fn a_role_gives_what_it_says_and_no_more() {
        let (ta, tb) = (Uuid::from_u128(10), Uuid::from_u128(11));
        let other = Some(Uuid::from_u128(2));
        let role = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            with(OrgRole::Member, Perms::for_member(OrgRole::Member, false, &names), &[(ta, TeamRole::Member)])
        };
        // One resource, all teams; managing includes creating, also org-wide.
        let computers = role(&["computers.manage"]);
        assert!(computers.can_manage(Res::Computers, Some(tb), other) && computers.can_create(Res::Computers, None));
        for r in [Res::Agents, Res::Storage, Res::Vault] {
            assert!(!computers.can_view(r, Some(tb)) && !computers.can_create(r, Some(ta)));
        }
        assert!(!computers.is_admin() && !computers.can(Perm::KeysCreate));
        // An empty role takes away even what members usually have; using the team's things stays.
        let viewer = role(&[]);
        assert!(viewer.can_view(Res::Agents, Some(ta)) && !viewer.can_create(Res::Agents, Some(ta)));
        // Names from a later version give nothing.
        assert_eq!(role(&["moon.manage"]).perms, Perms::default());
    }

    #[test]
    fn roles_add_up() {
        let names = |n: &[&str]| n.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let two = Perms::for_member(OrgRole::Member, false, &names(&["audit.view", "agents.manage", "audit.view"]));
        assert_eq!(two.names(), ["audit.view", "agents.create", "agents.manage"]);
        // A plain member with a role keeps what members have.
        let more = Perms::for_member(OrgRole::Member, true, &names(&["audit.view"]));
        assert!(more.covers(Perms::member()) && more.has(Perm::AuditView));
        assert_eq!(Perms::for_member(OrgRole::Admin, false, &[]), Perms::all());
    }

    #[test]
    fn restricted_agents() {
        let (agent, ta, tb) = (Uuid::from_u128(5), Uuid::from_u128(10), Uuid::from_u128(11));
        let (me, other) = (Some(Uuid::from_u128(1)), Some(Uuid::from_u128(2)));
        let listed = |mut a: Access, on: bool| {
            a.restricted.insert(agent, on);
            a
        };
        let member = access(OrgRole::Member, &[(ta, TeamRole::Member)]);
        assert!(member.can_use(agent, Some(ta), other) && !member.can_use(agent, Some(tb), other));
        // The list replaces the team, both ways.
        let (on, off) = (listed(member.clone(), true), listed(member, false));
        assert!(on.can_use(agent, Some(tb), other) && !on.can_manage(Res::Agents, Some(tb), other));
        assert!(!off.can_use(agent, Some(ta), other) && !off.can_use(agent, None, other));
        // Whoever manages it always can: its creator, the team's maintainers, admins.
        assert!(off.can_use(agent, Some(ta), me));
        assert!(listed(access(OrgRole::Member, &[(ta, TeamRole::Maintainer)]), false).can_use(agent, Some(ta), other));
        assert!(listed(access(OrgRole::Admin, &[]), false).can_use(agent, Some(tb), other));
        // Other agents are not affected.
        assert!(off.can_use(Uuid::from_u128(6), Some(ta), other));
    }

    #[test]
    fn nobody_gives_more_than_they_have() {
        let p = |names: &[&str]| Perms::of(names.iter().map(|n| Perm::parse(n).unwrap()));
        let hr = with(OrgRole::Member, p(&["members.manage", "keys.create"]), &[]);
        assert!(hr.may_assign(OrgRole::Member, p(&["keys.create"])) && hr.may_assign(OrgRole::Member, p(&[])));
        assert!(!hr.may_assign(OrgRole::Member, p(&["vault.manage"])));
        assert!(!hr.may_assign(OrgRole::Member, Perms::member()));
        assert!(!hr.may_assign(OrgRole::Admin, Perms::all()) && !hr.may_assign(OrgRole::Owner, Perms::all()));
        // Without the permission, not even an empty role.
        assert!(!access(OrgRole::Member, &[]).may_assign(OrgRole::Member, p(&[])));
        let admin = access(OrgRole::Admin, &[]);
        assert!(admin.may_assign(OrgRole::Admin, Perms::all()) && !admin.may_assign(OrgRole::Owner, Perms::all()));
        assert!(access(OrgRole::Owner, &[]).may_assign(OrgRole::Owner, Perms::all()));
    }

    #[test]
    fn names_are_unique_and_come_back() {
        for (i, (p, name)) in Perm::ALL.iter().enumerate() {
            assert_eq!((*p as usize, Perm::parse(name)), (i, Some(*p)));
        }
        let all: Vec<String> = Perms::all().names().iter().map(|n| n.to_string()).collect();
        assert_eq!((all.len(), Perms::from_names(&all)), (Perm::ALL.len(), Perms::all()));
    }
}
