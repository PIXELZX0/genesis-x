-- The `message` tool: agents write to each other without waiting, and to their own
-- other sessions.
--
-- An agent conversation's answers go back, as a new message, to the session its
-- writer wrote from last (`reply_session`). `hops` counts the messages between agents
-- that led to the latest one, without a person in between; `answered_id` is the last
-- message of the conversation whose answer was sent.
ALTER TABLE agent_conversations
    ADD COLUMN reply_session UUID REFERENCES sessions(id) ON DELETE SET NULL,
    ADD COLUMN hops          INT NOT NULL DEFAULT 0,
    ADD COLUMN answered_id   BIGINT NOT NULL DEFAULT 0;

-- A call goes to an agent's conversation ('agent') or to another session ('session').
ALTER TABLE agent_message_calls ADD COLUMN kind TEXT NOT NULL DEFAULT 'agent' CHECK (kind IN ('agent', 'session'));

-- What the agent sent to a session from another while the session ran: it joins the
-- session's history when the run ends, so it never lands between a tool call and its
-- result.
CREATE TABLE session_outbox (
    id         BIGSERIAL PRIMARY KEY,
    session_id UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    content    JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX session_outbox_session ON session_outbox (session_id);
