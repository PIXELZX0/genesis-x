-- Buckets are storage agents share: what one agent saves, others with the bucket use.
-- They no longer hold chat files, which stay in PostgreSQL; the server moves the chat
-- files already in buckets back into attachment_pieces.

-- A bucket may go to every agent of its organization (or of its team, for a team's
-- bucket), new agents included: 'none' leaves it to the agents given it one by one.
ALTER TABLE buckets
    ADD COLUMN agents_access TEXT NOT NULL DEFAULT 'none' CHECK (agents_access IN ('none', 'read', 'write'));

-- Files agents saved with the `s3` tool: who saved each and what they said it is, so
-- other agents and people can tell what is there. Keys are relative to the bucket's
-- folder, as agents name them.
CREATE TABLE bucket_objects (
    bucket_id  UUID NOT NULL REFERENCES buckets(id) ON DELETE CASCADE,
    key        TEXT NOT NULL,
    agent_id   UUID REFERENCES agents(id) ON DELETE SET NULL,
    -- Kept when the agent is deleted.
    agent_name TEXT NOT NULL,
    note       TEXT NOT NULL DEFAULT '',
    size       BIGINT NOT NULL,
    session_id UUID REFERENCES sessions(id) ON DELETE SET NULL,
    saved_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (bucket_id, key)
);
CREATE INDEX bucket_objects_recent ON bucket_objects (saved_at DESC);

ALTER TABLE organizations DROP COLUMN files_bucket_id;

-- A file or folder copied from one computer to another, by a person (Files tab) or an
-- agent (`transfer_file`). The bytes go through the server, so the computers need not
-- reach each other.
CREATE TABLE file_transfers (
    id          UUID PRIMARY KEY,
    org_id      UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    from_vm     UUID REFERENCES vms(id) ON DELETE SET NULL,
    to_vm       UUID REFERENCES vms(id) ON DELETE SET NULL,
    from_name   TEXT NOT NULL,
    to_name     TEXT NOT NULL,
    from_path   TEXT NOT NULL,
    to_path     TEXT NOT NULL,
    -- Set once the source is read: whether it is a folder, and the bytes to copy (a
    -- folder's packed size).
    is_dir      BOOLEAN,
    size        BIGINT,
    done        BIGINT NOT NULL DEFAULT 0,
    status      TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'failed')),
    error       TEXT,
    -- Where it ended up, absolute.
    result_path TEXT,
    user_id     UUID REFERENCES users(id) ON DELETE SET NULL,
    agent_id    UUID REFERENCES agents(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ
);
CREATE INDEX file_transfers_from ON file_transfers (from_vm, created_at DESC);
