-- Channels from plugins: a plugin declares a channel (e.g. Matrix) with a bridge server,
-- and an agent's channel of kind 'plugin' runs through it.
ALTER TABLE agent_plugins ADD COLUMN channels JSONB NOT NULL DEFAULT '{}';

ALTER TABLE agent_channels DROP CONSTRAINT agent_channels_kind_check;
ALTER TABLE agent_channels ADD CONSTRAINT agent_channels_kind_check CHECK (kind IN ('telegram', 'slack', 'plugin'));
-- The installed plugin and the name of its channel; removing the plugin removes the channel.
ALTER TABLE agent_channels ADD COLUMN plugin_id UUID REFERENCES agent_plugins(id) ON DELETE CASCADE;
ALTER TABLE agent_channels ADD COLUMN plugin_channel TEXT;
ALTER TABLE agent_channels ADD CONSTRAINT agent_channels_plugin_check
    CHECK ((kind = 'plugin') = (plugin_id IS NOT NULL AND plugin_channel IS NOT NULL));
-- A plugin bridge's position in the message stream, as it returned it.
ALTER TABLE agent_channels ADD COLUMN poll_cursor TEXT;
