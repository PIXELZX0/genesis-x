-- Someone can have several of the organization's roles, and what they allow adds up.
-- `plain`: the usual permissions of a member too. Without it only the roles count.
CREATE TABLE org_member_roles (
    org_id  UUID NOT NULL,
    user_id UUID NOT NULL,
    role_id UUID NOT NULL,
    PRIMARY KEY (org_id, user_id, role_id),
    FOREIGN KEY (org_id, user_id) REFERENCES org_members (org_id, user_id) ON DELETE CASCADE,
    -- A role in use cannot be deleted (see 0053).
    FOREIGN KEY (org_id, role_id) REFERENCES org_roles (org_id, id)
);
CREATE INDEX org_member_roles_role ON org_member_roles (org_id, role_id);
ALTER TABLE org_members ADD COLUMN plain BOOLEAN NOT NULL DEFAULT TRUE;
UPDATE org_members SET plain = FALSE WHERE role_id IS NOT NULL;
INSERT INTO org_member_roles (org_id, user_id, role_id)
    SELECT org_id, user_id, role_id FROM org_members WHERE role_id IS NOT NULL;
ALTER TABLE org_members DROP COLUMN role_id;

CREATE TABLE org_invite_roles (
    invite_id UUID NOT NULL REFERENCES org_invites(id) ON DELETE CASCADE,
    org_id    UUID NOT NULL,
    role_id   UUID NOT NULL,
    PRIMARY KEY (invite_id, role_id),
    FOREIGN KEY (org_id, role_id) REFERENCES org_roles (org_id, id)
);
CREATE INDEX org_invite_roles_role ON org_invite_roles (org_id, role_id);
ALTER TABLE org_invites ADD COLUMN plain BOOLEAN NOT NULL DEFAULT TRUE;
UPDATE org_invites SET plain = FALSE WHERE role_id IS NOT NULL;
INSERT INTO org_invite_roles (invite_id, org_id, role_id)
    SELECT id, org_id, role_id FROM org_invites WHERE role_id IS NOT NULL;
ALTER TABLE org_invites DROP COLUMN role_id;

-- Who may use an agent. Not restricted: its team, or everyone when it has none.
-- Restricted: the people and roles listed here, and always those who manage it. An
-- emptied list leaves only them, so removing someone or a role never opens an agent.
ALTER TABLE agents ADD COLUMN restricted BOOLEAN NOT NULL DEFAULT FALSE;
CREATE INDEX agents_restricted ON agents (org_id) WHERE restricted;
CREATE TABLE agent_access (
    agent_id UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    org_id   UUID NOT NULL,
    user_id  UUID,
    role_id  UUID,
    CHECK (num_nonnulls(user_id, role_id) = 1),
    FOREIGN KEY (org_id, user_id) REFERENCES org_members (org_id, user_id) ON DELETE CASCADE,
    FOREIGN KEY (org_id, role_id) REFERENCES org_roles (org_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX agent_access_user ON agent_access (agent_id, user_id) WHERE user_id IS NOT NULL;
CREATE UNIQUE INDEX agent_access_role ON agent_access (agent_id, role_id) WHERE role_id IS NOT NULL;
CREATE INDEX agent_access_of_user ON agent_access (org_id, user_id);
CREATE INDEX agent_access_of_role ON agent_access (org_id, role_id);
