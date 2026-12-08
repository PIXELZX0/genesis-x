-- Passkeys (WebAuthn credentials) users sign in with instead of a password.
CREATE TABLE passkeys (
    id            UUID PRIMARY KEY,
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    credential_id BYTEA NOT NULL UNIQUE,
    -- COSE_Key as the authenticator encoded it, and its COSE algorithm (-7, -8, -257).
    public_key    BYTEA NOT NULL,
    algorithm     INTEGER NOT NULL,
    sign_count    BIGINT NOT NULL DEFAULT 0,
    -- Host name the passkey is scoped to (WebAuthn relying party ID).
    rp_id         TEXT NOT NULL,
    name          TEXT NOT NULL,
    transports    TEXT[] NOT NULL DEFAULT '{}',
    aaguid        UUID,
    backed_up     BOOLEAN NOT NULL DEFAULT FALSE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at  TIMESTAMPTZ
);
CREATE INDEX passkeys_user ON passkeys (user_id);

-- Outstanding WebAuthn challenges; each is used once. user_id is set when registering.
CREATE TABLE webauthn_challenges (
    challenge  BYTEA PRIMARY KEY,
    purpose    TEXT NOT NULL CHECK (purpose IN ('register', 'login')),
    user_id    UUID REFERENCES users(id) ON DELETE CASCADE,
    origin     TEXT NOT NULL,
    rp_id      TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
