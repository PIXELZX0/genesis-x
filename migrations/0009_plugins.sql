-- Plugins: packages of skills and MCP servers that agents install from plugin repositories.

-- GitHub repositories an organization installs plugins from. The official repository
-- (`is_default`) is added to every organization and cannot be removed.
CREATE TABLE plugin_repos (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    -- "owner/repo" or "owner/repo@ref" on GitHub.
    source      TEXT NOT NULL,
    is_default  BOOLEAN NOT NULL DEFAULT FALSE,
    -- From the repository's marketplace.json, refreshed on each sync.
    name        TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    catalog     JSONB NOT NULL DEFAULT '[]',
    synced_at   TIMESTAMPTZ,
    error       TEXT,
    created_by  UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX plugin_repos_source ON plugin_repos (org_id, lower(source));

-- A plugin installed on an agent: a snapshot taken at install (or update) time, so runs
-- never depend on GitHub being reachable.
CREATE TABLE agent_plugins (
    id           UUID PRIMARY KEY,
    agent_id     UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    repo_id      UUID REFERENCES plugin_repos(id) ON DELETE SET NULL,
    source       TEXT NOT NULL,
    name         TEXT NOT NULL,
    version      TEXT,
    description  TEXT NOT NULL DEFAULT '',
    digest       TEXT NOT NULL,
    -- [{name, description, path, body}]
    skills       JSONB NOT NULL DEFAULT '[]',
    -- MCP server configurations by name, as the plugin declares them.
    mcp_servers  JSONB NOT NULL DEFAULT '{}',
    -- [{name, required}]: ${VAR} placeholders in those configurations.
    vars         JSONB NOT NULL DEFAULT '[]',
    -- The plugin's files as tar.gz, unpacked on a VM when a skill or MCP server needs them.
    bundle       BYTEA NOT NULL,
    -- Encrypted JSON object with the values for `vars`.
    env_enc      BYTEA,
    enabled      BOOLEAN NOT NULL DEFAULT TRUE,
    installed_by UUID REFERENCES users(id) ON DELETE SET NULL,
    installed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (agent_id, name)
);
CREATE INDEX agent_plugins_repo ON agent_plugins (repo_id);
