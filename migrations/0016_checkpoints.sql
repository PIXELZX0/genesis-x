-- Forks: a chat copied from another session up to one of its messages.
ALTER TABLE sessions ADD COLUMN forked_from_session_id UUID REFERENCES sessions(id) ON DELETE SET NULL;
ALTER TABLE sessions ADD COLUMN forked_from_message_id BIGINT;

-- Snapshots of a computer's disk, kept on its node.
CREATE TABLE vm_snapshots (
    id          UUID PRIMARY KEY,
    vm_id       UUID NOT NULL REFERENCES vms(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    status      TEXT NOT NULL DEFAULT 'creating' CHECK (status IN ('creating', 'ready', 'error')),
    error       TEXT,
    size_bytes  BIGINT,
    created_by  UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (vm_id, name)
);
