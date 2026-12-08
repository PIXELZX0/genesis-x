-- Email over SMTP.

-- The server's own mail (password resets, invitations), set by system administrators.
-- At most one row.
CREATE TABLE system_smtp (
    id           BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (id),
    host         TEXT NOT NULL,
    port         INTEGER NOT NULL,
    security     TEXT NOT NULL CHECK (security IN ('starttls', 'tls', 'none')),
    username     TEXT,
    password_enc BYTEA,
    from_address TEXT NOT NULL,
    from_name    TEXT,
    updated_by   UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- An organization's mail servers, which agents send email through.
CREATE TABLE mail_servers (
    id                 UUID PRIMARY KEY,
    org_id             UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name               TEXT NOT NULL,
    host               TEXT NOT NULL,
    port               INTEGER NOT NULL,
    security           TEXT NOT NULL CHECK (security IN ('starttls', 'tls', 'none')),
    username           TEXT,
    password_enc       BYTEA,
    from_address       TEXT NOT NULL,
    from_name          TEXT,
    -- Addresses (a@b.com) and domains (b.com) agents may send to; empty allows any.
    allowed_recipients TEXT[] NOT NULL DEFAULT '{}',
    created_by         UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, name)
);

ALTER TABLE agents ADD COLUMN mail_server_id UUID REFERENCES mail_servers(id) ON DELETE SET NULL;

-- Password reset links; each is used once.
CREATE TABLE password_resets (
    token_hash TEXT PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX password_resets_user ON password_resets (user_id);

-- Invitations, by email, for people who have no account yet.
CREATE TABLE org_invites (
    id         UUID PRIMARY KEY,
    org_id     UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    email      TEXT NOT NULL,
    role       TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'member')),
    token_hash TEXT NOT NULL UNIQUE,
    invited_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    UNIQUE (org_id, email)
);
