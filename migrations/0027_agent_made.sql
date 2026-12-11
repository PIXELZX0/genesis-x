-- Agents may add MCP servers to themselves and make their own schedules (when their
-- permissions allow); they change or remove only what they made.
ALTER TABLE schedules ADD COLUMN created_by_agent UUID REFERENCES agents(id) ON DELETE SET NULL;
ALTER TABLE mcp_servers ADD COLUMN created_by_agent UUID REFERENCES agents(id) ON DELETE SET NULL;
