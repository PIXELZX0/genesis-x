-- Tool calls that wait for a person (the agent's tool policy said "ask"). While any
-- call of a turn is pending the session is 'waiting' and holds no worker; a decision
-- (or the timeout) queues the session again and the run picks up where it stopped.
CREATE TABLE approvals (
    id           UUID PRIMARY KEY,
    org_id       UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    agent_id     UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    session_id   UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    tool_call_id TEXT NOT NULL,
    tool         TEXT NOT NULL,
    input        JSONB NOT NULL,
    -- The rule that asked, e.g. "bash · git push* → ask".
    rule         TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'denied', 'expired')),
    decided_by   UUID REFERENCES users(id) ON DELETE SET NULL,
    decided_at   TIMESTAMPTZ,
    note         TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,
    UNIQUE (session_id, tool_call_id)
);
CREATE INDEX approvals_org_pending_idx ON approvals (org_id, created_at DESC) WHERE status = 'pending';
CREATE INDEX approvals_org_idx ON approvals (org_id, created_at DESC);
