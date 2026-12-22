-- Tool calls a script made (the `script` tool): the call of the script they belong to.
ALTER TABLE tool_calls ADD COLUMN parent_id TEXT;
