-- The character an agent appears as (see CHARACTERS in api/agents.rs). Agents that exist
-- already are dealt one each, in the order they were made, so a team looks varied.
ALTER TABLE agents ADD COLUMN character TEXT NOT NULL DEFAULT 'exi';
-- '#rrggbb'; NULL is the character's own colour.
ALTER TABLE agents ADD COLUMN character_color TEXT;

UPDATE agents a SET character = (ARRAY['exi','nova','puff','dew','tofu','mochi','boo','bean'])[1 + (o.n - 1) % 8]
FROM (SELECT id, row_number() OVER (PARTITION BY org_id ORDER BY created_at, id) AS n FROM agents) o
WHERE o.id = a.id;
