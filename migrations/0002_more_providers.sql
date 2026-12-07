-- More model providers (Gemini, Vertex AI, Bedrock, ChatGPT Codex, gateways), and a
-- region setting for the cloud ones.
ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'openai_compat', 'echo'
));
ALTER TABLE provider_credentials ADD COLUMN region TEXT;
