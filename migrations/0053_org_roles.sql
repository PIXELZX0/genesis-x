-- Roles an organization makes for itself: a name and the permissions it gives (rbac.rs
-- lists them). Someone with one keeps role 'member' and has the role's permissions in
-- place of a member's usual ones.
CREATE TABLE org_roles (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    permissions TEXT[] NOT NULL DEFAULT '{}',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, id)
);
CREATE UNIQUE INDEX org_roles_name ON org_roles (org_id, lower(name));

-- A role in use cannot be deleted: falling back to a plain member could give someone
-- more than their role did.
ALTER TABLE org_members
    ADD COLUMN role_id UUID,
    ADD FOREIGN KEY (org_id, role_id) REFERENCES org_roles (org_id, id),
    ADD CHECK (role_id IS NULL OR role = 'member');
ALTER TABLE org_invites
    ADD COLUMN role_id UUID,
    ADD FOREIGN KEY (org_id, role_id) REFERENCES org_roles (org_id, id),
    ADD CHECK (role_id IS NULL OR role = 'member');
CREATE INDEX org_members_role ON org_members (org_id, role_id) WHERE role_id IS NOT NULL;
