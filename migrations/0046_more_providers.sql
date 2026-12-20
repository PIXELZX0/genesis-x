-- OpenAI, Vercel AI Gateway, SubQ, Groq, Cerebras, DeepSeek, Moonshot (Kimi) and Z.ai.
ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'venice', 'openai', 'vercel', 'subq', 'groq', 'cerebras', 'deepseek', 'moonshot', 'zai',
    'openai_compat', 'voyage', 'elevenlabs', 'echo'
));
