-- Plugins installed for the whole organization: a row with no agent belongs to every
-- agent of `org_id`, those made later too. An agent's own install of the same plugin
-- takes its place for that agent.
ALTER TABLE agent_plugins ADD COLUMN org_id UUID REFERENCES organizations(id) ON DELETE CASCADE;
UPDATE agent_plugins p SET org_id = a.org_id FROM agents a WHERE a.id = p.agent_id;
ALTER TABLE agent_plugins ALTER COLUMN org_id SET NOT NULL;
ALTER TABLE agent_plugins ALTER COLUMN agent_id DROP NOT NULL;
CREATE UNIQUE INDEX agent_plugins_org_name ON agent_plugins (org_id, name) WHERE agent_id IS NULL;
CREATE INDEX agent_plugins_org ON agent_plugins (org_id) WHERE agent_id IS NULL;
