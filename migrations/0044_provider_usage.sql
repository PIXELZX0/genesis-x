-- One row per model call, so each provider's use over the last 5 hours, 7 days and
-- 30 days can be shown next to the limits the provider reports. Kept 35 days.
CREATE TABLE provider_usage (
    id                 BIGSERIAL PRIMARY KEY,
    credential_id      UUID NOT NULL REFERENCES provider_credentials(id) ON DELETE CASCADE,
    agent_id           UUID REFERENCES agents(id) ON DELETE SET NULL,
    model              TEXT NOT NULL DEFAULT '',
    at                 TIMESTAMPTZ NOT NULL DEFAULT now(),
    input_tokens       BIGINT NOT NULL DEFAULT 0,
    output_tokens      BIGINT NOT NULL DEFAULT 0,
    cache_read_tokens  BIGINT NOT NULL DEFAULT 0,
    cache_write_tokens BIGINT NOT NULL DEFAULT 0
);
CREATE INDEX provider_usage_credential_idx ON provider_usage (credential_id, at DESC);

-- What filled the model's context on the session's latest request (runtime/context.rs).
ALTER TABLE sessions ADD COLUMN context JSONB;

-- Venice (0.9.2) was added to the code but not to the allowed kinds, so adding a
-- Venice provider failed.
ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'venice', 'openai_compat', 'voyage', 'elevenlabs', 'echo'
));
