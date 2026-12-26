-- An HTTP API a plugin adds (`api` in its manifest), served under
-- /api/orgs/{org}/plugin-api/{plugin}. Only the organization's copy of a plugin serves one.
ALTER TABLE agent_plugins ADD COLUMN api jsonb;
-- The computer its server runs on; none until an admin picks one.
ALTER TABLE agent_plugins ADD COLUMN api_vm uuid REFERENCES vms(id) ON DELETE SET NULL;
-- The public routes ("POST /webhook") an admin opened to callers who are not signed in.
ALTER TABLE agent_plugins ADD COLUMN api_open text[] NOT NULL DEFAULT '{}';
CREATE INDEX agent_plugins_api_vm ON agent_plugins (api_vm) WHERE api_vm IS NOT NULL;
