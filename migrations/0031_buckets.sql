-- S3 buckets an organization connects: AWS S3 or any service that speaks its API
-- (Cloudflare R2, MinIO, Backblaze B2, Wasabi, …). Agents given a bucket move files
-- between it and their computers with the `s3` tool, and an organization may keep its
-- chat files in one instead of PostgreSQL.
CREATE TABLE buckets (
    id            UUID PRIMARY KEY,
    org_id        UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    -- A team's bucket: only the team sees it and gives it to its agents.
    team_id       UUID REFERENCES teams(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    -- scheme://host[:port], e.g. https://s3.eu-west-1.amazonaws.com
    endpoint      TEXT NOT NULL,
    region        TEXT NOT NULL,
    bucket        TEXT NOT NULL,
    -- Keys of this connection live under it: empty or ending in '/'.
    prefix        TEXT NOT NULL DEFAULT '',
    path_style    BOOLEAN NOT NULL DEFAULT false,
    access_key_id TEXT NOT NULL,
    -- The secret access key, sealed with the master key.
    secret_enc    BYTEA NOT NULL,
    created_by    UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- The last connection test.
    checked_at    TIMESTAMPTZ,
    last_error    TEXT
);
CREATE UNIQUE INDEX buckets_name ON buckets (org_id, lower(name));

-- Which agents may use which buckets, and how.
CREATE TABLE agent_buckets (
    agent_id   UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    bucket_id  UUID NOT NULL REFERENCES buckets(id) ON DELETE CASCADE,
    access     TEXT NOT NULL CHECK (access IN ('read', 'write')),
    granted_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (agent_id, bucket_id)
);
CREATE INDEX agent_buckets_bucket ON agent_buckets (bucket_id);

-- Where new chat files of the organization go; NULL keeps them in PostgreSQL.
ALTER TABLE organizations ADD COLUMN files_bucket_id UUID REFERENCES buckets(id) ON DELETE SET NULL;

-- A chat file kept in a bucket instead of attachment_pieces. A bucket that still holds
-- chat files cannot be removed.
ALTER TABLE attachments
    ADD COLUMN bucket_id  UUID REFERENCES buckets(id),
    ADD COLUMN object_key TEXT;
CREATE INDEX attachments_bucket ON attachments (bucket_id) WHERE bucket_id IS NOT NULL;

-- Objects of deleted chat files, deleted from their bucket by housekeeping. No foreign
-- key: when the bucket itself goes, its rows are dropped unsent.
CREATE TABLE bucket_trash (
    id         BIGSERIAL PRIMARY KEY,
    bucket_id  UUID NOT NULL,
    object_key TEXT NOT NULL,
    attempts   INT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE FUNCTION attachments_trash_object() RETURNS trigger AS $$
BEGIN
    IF OLD.bucket_id IS NOT NULL AND OLD.object_key IS NOT NULL THEN
        INSERT INTO bucket_trash (bucket_id, object_key) VALUES (OLD.bucket_id, OLD.object_key);
    END IF;
    RETURN OLD;
END $$ LANGUAGE plpgsql;
CREATE TRIGGER attachments_trash AFTER DELETE ON attachments
    FOR EACH ROW EXECUTE FUNCTION attachments_trash_object();
