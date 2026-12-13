-- Agents in people's chats ('room' sessions), and agents writing to each other with
-- message_agent ('agent' sessions).
ALTER TABLE sessions DROP CONSTRAINT sessions_kind_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_kind_check
    CHECK (kind IN ('chat', 'task', 'schedule', 'webhook', 'api', 'delegate', 'channel', 'eval', 'room', 'agent'));

-- Agents in a group or team chat. Each has one session for the room; the room's new
-- messages reach it as one message per run, and its replies are posted to the room.
CREATE TABLE room_agents (
    room_id    UUID NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    agent_id   UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    session_id UUID REFERENCES sessions(id) ON DELETE SET NULL,
    -- The last room message the agent was given.
    seen_id    BIGINT NOT NULL DEFAULT 0,
    -- The last message of its session already posted to the room.
    posted_id  BIGINT NOT NULL DEFAULT 0,
    added_by   UUID REFERENCES users(id) ON DELETE SET NULL,
    added_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (room_id, agent_id)
);
CREATE INDEX room_agents_agent ON room_agents (agent_id);
CREATE UNIQUE INDEX room_agents_session ON room_agents (session_id);

-- Messages from agents, and notices from Genesis X itself (an agent stopped, needs
-- an approval, or agents talked to each other for too long).
ALTER TABLE room_messages
    ADD COLUMN agent_id   UUID REFERENCES agents(id) ON DELETE SET NULL,
    ADD COLUMN agent_name TEXT,
    ADD COLUMN kind       TEXT NOT NULL DEFAULT 'text' CHECK (kind IN ('text', 'notice'));

-- What one agent and another have said to each other: one session of the agent written
-- to, per pair, kept until someone deletes it or the writer starts over.
CREATE TABLE agent_conversations (
    from_agent UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    to_agent   UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    session_id UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (from_agent, to_agent)
);
CREATE UNIQUE INDEX agent_conversations_session ON agent_conversations (session_id);

-- Each message_agent call, so the chat can link the call to the conversation it went to.
CREATE TABLE agent_message_calls (
    session_id         UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    tool_call_id       TEXT NOT NULL,
    conversation_id    UUID REFERENCES sessions(id) ON DELETE SET NULL,
    to_agent           UUID REFERENCES agents(id) ON DELETE SET NULL,
    to_agent_name      TEXT NOT NULL,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (session_id, tool_call_id)
);
