-- Prompt cache efficiency: memories recalled for a message are kept with it, so later
-- requests send the same bytes and the provider's prompt cache keeps matching; and
-- cache reads and writes are counted.
ALTER TABLE messages ADD COLUMN recall TEXT;
ALTER TABLE sessions
    ADD COLUMN cache_read_tokens  BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN cache_write_tokens BIGINT NOT NULL DEFAULT 0;
ALTER TABLE agent_usage_daily
    ADD COLUMN cache_read_tokens  BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN cache_write_tokens BIGINT NOT NULL DEFAULT 0;
