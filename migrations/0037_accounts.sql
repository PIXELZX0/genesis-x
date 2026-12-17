-- Channels become accounts: an organization's Telegram, Slack and plugin bots, each
-- attached to at most one agent. An account with no agent waits: nobody answers on it.
ALTER TABLE agent_channels ADD COLUMN org_id UUID REFERENCES organizations(id) ON DELETE CASCADE;
UPDATE agent_channels c SET org_id = a.org_id FROM agents a WHERE a.id = c.agent_id;
ALTER TABLE agent_channels ALTER COLUMN org_id SET NOT NULL;
CREATE INDEX agent_channels_org_idx ON agent_channels (org_id);

-- Deleting an agent leaves its accounts unattached. A plugin's account still goes with
-- the plugin (plugin_id cascades); the server never leaves one without an agent.
ALTER TABLE agent_channels ALTER COLUMN agent_id DROP NOT NULL;
ALTER TABLE agent_channels DROP CONSTRAINT agent_channels_agent_id_fkey;
ALTER TABLE agent_channels ADD CONSTRAINT agent_channels_agent_id_fkey
    FOREIGN KEY (agent_id) REFERENCES agents(id) ON DELETE SET NULL;
