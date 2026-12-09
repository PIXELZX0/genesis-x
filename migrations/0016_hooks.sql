-- Hooks: signed HTTP calls Genesis X makes when an agent's run reaches an event.
CREATE TABLE agent_hooks (
    id           UUID PRIMARY KEY,
    agent_id     UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    event        TEXT NOT NULL CHECK (event IN ('before_tool', 'after_tool', 'run_end')),
    url          TEXT NOT NULL,
    -- Tool names or globs the tool events apply to; empty means every tool.
    tools        TEXT[] NOT NULL DEFAULT '{}',
    -- before_tool only: wait for the answer, and deny the call when the hook fails.
    blocking     BOOLEAN NOT NULL DEFAULT false,
    timeout_ms   INTEGER NOT NULL DEFAULT 5000,
    secret_enc   BYTEA NOT NULL,
    enabled      BOOLEAN NOT NULL DEFAULT true,
    last_status  TEXT,
    last_at      TIMESTAMPTZ,
    created_by   UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX agent_hooks_agent_idx ON agent_hooks (agent_id);
