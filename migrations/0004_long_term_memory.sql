-- Long-term memory: one document per agent. The whole memory section of the system
-- prompt is built when a session's first run starts and kept in `memory_snapshot`,
-- so edits apply from the next session.
ALTER TABLE agents
    ADD COLUMN long_term_memory TEXT NOT NULL DEFAULT '',
    ADD COLUMN long_term_memory_updated_at TIMESTAMPTZ;
ALTER TABLE sessions ADD COLUMN memory_snapshot TEXT;

-- Keyword search over past sessions: the text and tool calls of each message
-- (not tool results, which can be large), with a trigram index for ILIKE.
CREATE EXTENSION IF NOT EXISTS pg_trgm;
ALTER TABLE messages ADD COLUMN search_text TEXT GENERATED ALWAYS AS (
    jsonb_path_query_array(content, '$[*] ? (@.type == "text").text')::text || ' ' ||
    jsonb_path_query_array(content, '$[*] ? (@.type == "tool_use").input')::text
) STORED;
CREATE INDEX messages_search_idx ON messages USING gin (search_text gin_trgm_ops);
