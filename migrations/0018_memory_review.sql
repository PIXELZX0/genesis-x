-- Memory review: after a session goes quiet, the agent's model reads it and proposes
-- what to keep. Proposals are applied at once or wait for a person (harness
-- `memory_review`: suggest or auto).
ALTER TABLE sessions ADD COLUMN memory_reviewed_through BIGINT;

CREATE TABLE memory_suggestions (
    id          UUID PRIMARY KEY,
    agent_id    UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    session_id  UUID REFERENCES sessions(id) ON DELETE SET NULL,
    -- long_term_append {text} | long_term_edit {old, new} | memo_write {name, description, content}
    kind        TEXT NOT NULL CHECK (kind IN ('long_term_append', 'long_term_edit', 'memo_write')),
    change      JSONB NOT NULL,
    reason      TEXT NOT NULL DEFAULT '',
    status      TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'applied', 'rejected', 'failed')),
    error       TEXT,
    decided_by  UUID REFERENCES users(id) ON DELETE SET NULL,
    decided_at  TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX memory_suggestions_agent_idx ON memory_suggestions (agent_id, status, created_at DESC);
