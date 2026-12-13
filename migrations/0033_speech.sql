-- Voyage AI (embeddings) and ElevenLabs (speech to text) providers, and one
-- speech-to-text model per organization for dictation in chats and the apps.
ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'openai_compat', 'voyage', 'elevenlabs', 'echo'
));

ALTER TABLE organizations
    ADD COLUMN speech_credential_id UUID REFERENCES provider_credentials(id) ON DELETE SET NULL,
    -- For recordings.
    ADD COLUMN speech_model TEXT,
    -- For live dictation; NULL when the provider has none.
    ADD COLUMN speech_live_model TEXT,
    -- An ISO-639 code, or NULL to detect the language.
    ADD COLUMN speech_language TEXT;
