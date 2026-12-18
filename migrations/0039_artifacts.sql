-- Artifacts: pages, documents, diagrams and code an agent makes with the `artifact`
-- tool. People see them beside the chat, keep every version, and share them with the
-- organization or with anyone who has the link.
CREATE TABLE artifacts (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    agent_id    UUID REFERENCES agents(id) ON DELETE SET NULL,
    -- Kept when the agent is deleted.
    agent_name  TEXT NOT NULL,
    -- The session it was made in; the artifact stays when the session is deleted.
    session_id  UUID REFERENCES sessions(id) ON DELETE SET NULL,
    -- Whose it is: the person the session works for, when there is one.
    owner_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    -- The agent's name for it within the session (`budget-chart`), so it can change it.
    slug        TEXT NOT NULL,
    title       TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('html', 'markdown', 'svg', 'mermaid', 'react', 'code')),
    -- For code: the language (python, rust, ...).
    language    TEXT,
    version     INT NOT NULL DEFAULT 1,
    -- private: the owner and the organization's admins; org: every member; public:
    -- anyone with the link (share_token), without signing in.
    share       TEXT NOT NULL DEFAULT 'private' CHECK (share IN ('private', 'org', 'public')),
    share_token TEXT UNIQUE,
    shared_at   TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (session_id, slug)
);
CREATE INDEX artifacts_org ON artifacts (org_id, updated_at DESC);
CREATE INDEX artifacts_owner ON artifacts (owner_id, updated_at DESC);

CREATE TABLE artifact_versions (
    artifact_id  UUID NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
    version      INT NOT NULL,
    title        TEXT NOT NULL,
    kind         TEXT NOT NULL,
    language     TEXT,
    content      TEXT NOT NULL,
    -- create, update (a replacement inside it) or rewrite.
    action       TEXT NOT NULL,
    tool_call_id TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (artifact_id, version)
);

-- Every agent may make artifacts; it can be turned off per agent like any tool group.
UPDATE agents SET tools = array_append(tools, 'artifacts') WHERE NOT ('artifacts' = ANY(tools));
ALTER TABLE agents ALTER COLUMN tools SET DEFAULT '{shell,files,artifacts}';
