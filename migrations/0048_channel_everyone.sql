-- A channel can answer everyone who writes to it, whoever is on its allowed list.
ALTER TABLE agent_channels ADD COLUMN everyone BOOLEAN NOT NULL DEFAULT false;
