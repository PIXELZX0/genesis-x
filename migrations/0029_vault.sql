-- The vault: logins (username, password, one-time code, passkeys) and API keys that
-- people keep for themselves, a team or the whole organization, and give to agents.
-- Agents use them through the credentials tool without ever reading the secrets.
CREATE TABLE vault_items (
    id               UUID PRIMARY KEY,
    org_id           UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    team_id          UUID REFERENCES teams(id) ON DELETE CASCADE,
    -- A personal item: only this person sees and manages it, organization admins included.
    owner_id         UUID REFERENCES users(id) ON DELETE CASCADE,
    kind             TEXT NOT NULL CHECK (kind IN ('login', 'api_key')),
    name             TEXT NOT NULL,
    username         TEXT,
    -- Host names the item may be used on; a subdomain matches its parent.
    sites            TEXT[] NOT NULL DEFAULT '{}',
    -- The environment variable an API key is given to commands as.
    env_name         TEXT,
    -- The password or API key, sealed with the master key.
    secret_enc       BYTEA,
    -- One-time code settings ({secret, digits, period, algorithm}), sealed.
    totp_enc         BYTEA,
    notes            TEXT NOT NULL DEFAULT '',
    created_by       UUID REFERENCES users(id) ON DELETE SET NULL,
    created_by_agent UUID REFERENCES agents(id) ON DELETE SET NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at     TIMESTAMPTZ,
    CHECK (owner_id IS NULL OR team_id IS NULL)
);
CREATE UNIQUE INDEX vault_items_name ON vault_items (org_id, COALESCE(owner_id, '00000000-0000-0000-0000-000000000000'), lower(name));

-- Passkeys of a login. The vault is the authenticator: it keeps the private key and
-- signs for agents' browsers and for the iOS app's AutoFill.
CREATE TABLE vault_passkeys (
    id            UUID PRIMARY KEY,
    item_id       UUID NOT NULL REFERENCES vault_items(id) ON DELETE CASCADE,
    rp_id         TEXT NOT NULL,
    credential_id BYTEA NOT NULL UNIQUE,
    user_handle   BYTEA NOT NULL,
    user_name     TEXT NOT NULL DEFAULT '',
    display_name  TEXT NOT NULL DEFAULT '',
    -- The P-256 private key (32 bytes), sealed.
    key_enc       BYTEA NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at  TIMESTAMPTZ
);
CREATE INDEX vault_passkeys_item ON vault_passkeys (item_id);
CREATE INDEX vault_passkeys_rp ON vault_passkeys (rp_id);

-- Which agents may use which items.
CREATE TABLE agent_vault_items (
    agent_id   UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    item_id    UUID NOT NULL REFERENCES vault_items(id) ON DELETE CASCADE,
    granted_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (agent_id, item_id)
);
CREATE INDEX agent_vault_items_item ON agent_vault_items (item_id);

-- The vault opens only after the person proves it is them again, with their password or
-- a passkey. Each open lasts while it is used (see vault::UNLOCK_MINUTES), per sign-in:
-- a panel or app session ('s:' and its token hash) or an API key ('k:' and its id).
CREATE TABLE vault_unlocks (
    credential TEXT PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

-- One-time codes the sign-in page gives the iOS app after checking a password or a
-- passkey in the browser (for servers whose domain the app cannot use passkeys at). The
-- app proves it asked for the code with the verifier behind `challenge` (PKCE, S256).
CREATE TABLE app_auth_codes (
    code_hash  TEXT PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    purpose    TEXT NOT NULL CHECK (purpose IN ('signin', 'unlock')),
    challenge  TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

-- Passkey challenges to open the vault (`vault`), besides registering and signing in.
ALTER TABLE webauthn_challenges DROP CONSTRAINT webauthn_challenges_purpose_check;
ALTER TABLE webauthn_challenges ADD CONSTRAINT webauthn_challenges_purpose_check
    CHECK (purpose IN ('register', 'login', 'vault'));
