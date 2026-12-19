-- Subagents are on by default: agents that never set delegation get it, with the
-- default limits. Turning it off in an agent's settings removes the key again.
UPDATE agents SET harness = jsonb_set(harness, '{delegation}', '{}'::jsonb) WHERE NOT harness ? 'delegation';
