-- Reading a mail server's mailbox over IMAP, with the same login it sends with. A NULL
-- host means agents cannot read this mailbox.
ALTER TABLE mail_servers
    ADD COLUMN imap_host     TEXT,
    ADD COLUMN imap_port     INTEGER,
    ADD COLUMN imap_security TEXT CHECK (imap_security IN ('starttls', 'tls', 'none'));

-- Mailboxes made on a mail host (Mailcow, Mailu) are read on the same host.
UPDATE mail_servers SET imap_host = host, imap_port = 993, imap_security = 'tls'
 WHERE mail_host_id IS NOT NULL AND username IS NOT NULL AND password_enc IS NOT NULL;
