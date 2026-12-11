-- Mail hosts: mail servers (Mailcow, Mailu) whose admin API Genesis X creates mailboxes
-- through. An organization connects any number of them.
CREATE TABLE mail_hosts (
    id            UUID PRIMARY KEY,
    org_id        UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('mailcow', 'mailu')),
    url           TEXT NOT NULL,
    api_key_enc   BYTEA NOT NULL,
    -- Where agents send mail as the mailboxes made here.
    smtp_host     TEXT NOT NULL,
    smtp_port     INTEGER NOT NULL,
    smtp_security TEXT NOT NULL CHECK (smtp_security IN ('starttls', 'tls')),
    created_by    UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, name)
);

-- The mailbox (its address) a mail server was made for, and the host it is on; both NULL
-- for servers set up by hand. The host goes NULL when it is disconnected.
ALTER TABLE mail_servers
    ADD COLUMN mail_host_id UUID REFERENCES mail_hosts(id) ON DELETE SET NULL,
    ADD COLUMN mailbox      TEXT;
