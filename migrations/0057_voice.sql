-- Cohere (speech to text) and DashScope (Qwen speech) providers, and one
-- text-to-speech model and voice per organization.
ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'venice', 'openai', 'vercel', 'subq', 'groq', 'cerebras', 'deepseek', 'moonshot', 'zai',
    'canopywave', 'coralbricks',
    'openai_compat', 'voyage', 'elevenlabs', 'cohere', 'dashscope', 'echo'
));

ALTER TABLE organizations
    ADD COLUMN voice_credential_id UUID REFERENCES provider_credentials(id) ON DELETE SET NULL,
    ADD COLUMN voice_model TEXT,
    -- NULL for the model's default voice.
    ADD COLUMN voice_name TEXT;
