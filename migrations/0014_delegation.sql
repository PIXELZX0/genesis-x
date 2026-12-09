-- Subagents: a session an agent's delegate_task call started, with its limits.
ALTER TABLE sessions DROP CONSTRAINT sessions_kind_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_kind_check
    CHECK (kind IN ('chat', 'task', 'schedule', 'webhook', 'api', 'delegate'));
ALTER TABLE sessions
    ADD COLUMN parent_session_id   UUID REFERENCES sessions(id) ON DELETE CASCADE,
    ADD COLUMN parent_tool_call_id TEXT,
    -- Tool groups, turns and tokens the subagent is limited to.
    ADD COLUMN limits              JSONB;
CREATE INDEX sessions_parent_idx ON sessions (parent_session_id) WHERE parent_session_id IS NOT NULL;
