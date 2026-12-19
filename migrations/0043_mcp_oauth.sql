-- MCP servers signed in to with OAuth. The grant (client and tokens) is sealed like the
-- headers; the issuer is shown in the list, and oauth_error is set when a refresh
-- failed, so someone must sign in again.
ALTER TABLE mcp_servers ADD COLUMN oauth_enc BYTEA;
ALTER TABLE mcp_servers ADD COLUMN oauth_issuer TEXT;
ALTER TABLE mcp_servers ADD COLUMN oauth_error TEXT;

-- Sign-ins under way: the state sent to the authorization server finds the flow when
-- the person comes back. The PKCE verifier and client are sealed in data_enc. The
-- code waits in code_enc when the browser that comes back is not signed in as the
-- person who started (the iOS app's sign-in sheet): the app finishes it.
CREATE TABLE mcp_oauth_flows (
    state      TEXT PRIMARY KEY,
    agent_id   UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    -- Set when signing in again to a server already added.
    server_id  UUID REFERENCES mcp_servers(id) ON DELETE CASCADE,
    user_id    UUID REFERENCES users(id) ON DELETE CASCADE,
    data_enc   BYTEA NOT NULL,
    code_enc   BYTEA,
    return_to  TEXT,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX mcp_oauth_flows_expiry_idx ON mcp_oauth_flows (expires_at);
