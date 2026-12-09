-- Skills: instructions agents load on demand. The prompt lists only name and
-- description; the body is read with the `skill` tool.
CREATE TABLE skills (
    id                UUID PRIMARY KEY,
    org_id            UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    description       TEXT NOT NULL,
    body              TEXT NOT NULL,
    -- draft: written by an agent and not used until someone publishes it.
    status            TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'draft')),
    source            TEXT NOT NULL DEFAULT 'person' CHECK (source IN ('person', 'agent', 'import')),
    created_by        UUID REFERENCES users(id) ON DELETE SET NULL,
    created_by_agent  UUID REFERENCES agents(id) ON DELETE SET NULL,
    -- A change an agent proposed to an active skill, waiting to be published.
    pending_description TEXT,
    pending_body      TEXT,
    pending_agent     UUID REFERENCES agents(id) ON DELETE SET NULL,
    pending_at        TIMESTAMPTZ,
    use_count         INTEGER NOT NULL DEFAULT 0,
    last_used_at      TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, name)
);
