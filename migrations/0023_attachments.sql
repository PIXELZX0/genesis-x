-- Files people attach to chat messages. The server keeps the bytes so the chat can
-- offer them for download; a copy is placed on the agent's computer when the message
-- is sent, and the message's `file` block says where.
CREATE TABLE attachments (
    id         UUID PRIMARY KEY,
    org_id     UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    session_id UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    user_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    name       TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size       BIGINT NOT NULL,
    data       BYTEA NOT NULL,
    -- Set when a message carried it; unsent uploads are removed after a day.
    sent       BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX attachments_session ON attachments (session_id);
CREATE INDEX attachments_unsent ON attachments (created_at) WHERE NOT sent;
