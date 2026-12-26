-- TypeSafe: System One models, which model rules route requests with.
ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'venice', 'openai', 'vercel', 'subq', 'groq', 'cerebras', 'deepseek', 'moonshot', 'zai',
    'canopywave', 'coralbricks',
    'openai_compat', 'voyage', 'elevenlabs', 'cohere', 'dashscope', 'plugin', 'typesafe', 'echo'
));
