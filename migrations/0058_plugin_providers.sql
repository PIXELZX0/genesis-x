-- Model providers a plugin declares (`providers` in its plugin.json), by name.
ALTER TABLE agent_plugins ADD COLUMN providers JSONB NOT NULL DEFAULT '{}';

ALTER TABLE provider_credentials DROP CONSTRAINT IF EXISTS provider_credentials_kind_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_kind_check CHECK (kind IN (
    'anthropic', 'gemini', 'chatgpt_codex', 'vertex', 'bedrock',
    'openrouter', 'opencode_zen', 'opencode_go', 'openscale', 'orcarouter', 'crowllm', 'experiential',
    'venice', 'openai', 'vercel', 'subq', 'groq', 'cerebras', 'deepseek', 'moonshot', 'zai',
    'canopywave', 'coralbricks',
    'openai_compat', 'voyage', 'elevenlabs', 'cohere', 'dashscope', 'plugin', 'echo'
));

-- A provider of kind `plugin` reads its declaration from the organization's copy of the
-- plugin. The plugin cannot be removed while it has any: agents would lose their model.
ALTER TABLE provider_credentials
    ADD COLUMN plugin_id UUID REFERENCES agent_plugins(id),
    ADD COLUMN plugin_provider TEXT,
    ADD CONSTRAINT provider_credentials_plugin_check
        CHECK ((kind = 'plugin') = (plugin_id IS NOT NULL AND plugin_provider IS NOT NULL));
CREATE INDEX provider_credentials_plugin ON provider_credentials (plugin_id) WHERE plugin_id IS NOT NULL;
