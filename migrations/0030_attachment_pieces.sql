-- Chat files of any size: the bytes move into pieces of a few MiB, written and read one
-- at a time, so no file is ever held in memory whole.
CREATE TABLE attachment_pieces (
    attachment_id UUID NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
    n             INT NOT NULL,
    data          BYTEA NOT NULL,
    PRIMARY KEY (attachment_id, n)
);
INSERT INTO attachment_pieces (attachment_id, n, data) SELECT id, 0, data FROM attachments;
ALTER TABLE attachments DROP COLUMN data;

-- Server-wide settings system administrators change in the panel (one row).
CREATE TABLE system_settings (
    id                 BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    -- The largest file a chat takes, from people and from agents (send_file).
    max_attachment_mb  INT NOT NULL DEFAULT 500 CHECK (max_attachment_mb BETWEEN 1 AND 10240),
    updated_by         UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
