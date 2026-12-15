-- Calls that wait for a person to do something, not only to decide: a secret the agent
-- asks for (`request_secret`), which the person saves to the vault and gives to it, and
-- a computer's screen handed to a person (`request_takeover`) to sign in, solve a
-- CAPTCHA or pass a verification. They wait in approvals like any other call.
ALTER TABLE approvals
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'tool' CHECK (kind IN ('tool', 'secret', 'takeover')),
    -- takeover: the computer whose screen the person gets while the request waits.
    ADD COLUMN vm_id UUID REFERENCES vms(id) ON DELETE SET NULL,
    -- What the person did, for the agent: the vault item it got, or a note. Never a secret.
    ADD COLUMN result JSONB;
