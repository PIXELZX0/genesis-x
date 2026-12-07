/** Provider kinds the server supports (gx_llm::ProviderKind), with what each needs. */

export type ProviderKind =
  | 'anthropic'
  | 'gemini'
  | 'chatgpt_codex'
  | 'vertex'
  | 'bedrock'
  | 'openrouter'
  | 'opencode_zen'
  | 'opencode_go'
  | 'openscale'
  | 'orcarouter'
  | 'crowllm'
  | 'experiential'
  | 'openai_compat'
  | 'echo'

export interface KindInfo {
  id: ProviderKind
  label: string
  sub: string
  /** Example name for the Name field. */
  name: string
  /** Default endpoint (placeholder for the optional base URL); null = required/none. */
  base: string | null
  secret: null | { label: string; placeholder: string; hint?: string; optional?: boolean; multiline?: boolean }
  region?: { placeholder: string; hint: string }
  models: { placeholder: string; hint: string }
  /** Which models get the effort setting: all, only some families, or none. */
  effort: 'all' | 'some' | 'none'
  effortHint?: string
}

const gatewayModels = (extra: string) => ({
  placeholder: 'Optional, comma separated',
  hint: `Leave empty to load the list when it is short; otherwise agents type a model id. ${extra}`.trim(),
})

export const KINDS: KindInfo[] = [
  {
    id: 'anthropic', label: 'Anthropic', sub: 'Claude API', name: 'Anthropic · prod', base: 'https://api.anthropic.com',
    secret: { label: 'API key', placeholder: 'sk-ant-…' },
    models: { placeholder: '', hint: 'Leave empty for claude-opus-5-5, claude-sonnet-5-5 and claude-haiku-5-5.' },
    effort: 'all',
  },
  {
    id: 'gemini', label: 'Google Gemini', sub: 'AI Studio key', name: 'Gemini', base: 'https://generativelanguage.googleapis.com/v1beta',
    secret: { label: 'API key', placeholder: 'AIza…', hint: 'From Google AI Studio.' },
    models: { placeholder: 'Optional, comma separated', hint: 'Leave empty to load the list from Gemini.' },
    effort: 'all', effortHint: 'Sent as the thinking level (Gemini 3 and later).',
  },
  {
    id: 'chatgpt_codex', label: 'ChatGPT', sub: 'Codex · sign in', name: 'ChatGPT', base: null,
    secret: {
      label: 'Tokens', placeholder: '{ "tokens": { "access_token": "…", "refresh_token": "…" } }', multiline: true,
      hint: 'The contents of ~/.codex/auth.json. The server refreshes the tokens, so sign the CLI in again afterwards.',
    },
    models: { placeholder: 'Optional, comma separated', hint: 'Leave empty to load the models your ChatGPT plan offers.' },
    effort: 'all', effortHint: 'Sent as the reasoning effort; max becomes xhigh.',
  },
  {
    id: 'vertex', label: 'Vertex AI', sub: 'Google Cloud', name: 'Vertex · prod', base: null,
    secret: {
      label: 'Credentials', placeholder: '{ "type": "service_account", "project_id": "…", "private_key": "…" }', multiline: true,
      hint: 'Service-account key JSON. An express-mode API key works for Gemini models only.',
    },
    region: { placeholder: 'global', hint: 'Vertex location, e.g. us-east5. Empty means global.' },
    models: { placeholder: 'Optional, comma separated', hint: 'Leave empty to load the list from Vertex AI. claude-* models run through Anthropic on Vertex.' },
    effort: 'all',
  },
  {
    id: 'bedrock', label: 'Amazon Bedrock', sub: 'AWS', name: 'Bedrock', base: null,
    secret: {
      label: 'Credentials', placeholder: 'ABSK… or AKIA…:secret',
      hint: 'A Bedrock API key, or ACCESS_KEY_ID:SECRET_ACCESS_KEY[:SESSION_TOKEN].',
    },
    region: { placeholder: 'us-east-1', hint: 'AWS region. Empty means us-east-1.' },
    models: { placeholder: 'us.anthropic.claude-sonnet-5-5-v1:0', hint: 'Model or inference profile ids. Leave empty to load the catalog when it is short.' },
    effort: 'none', effortHint: 'Not sent to Bedrock.',
  },
  {
    id: 'openrouter', label: 'OpenRouter', sub: 'openrouter.ai', name: 'OpenRouter', base: 'https://openrouter.ai/api',
    secret: { label: 'API key', placeholder: 'sk-or-…' },
    models: { placeholder: 'anthropic/claude-sonnet-5.5, openai/gpt-5.5', hint: 'OpenRouter ids (vendor/model). Agents can also type any id.' },
    effort: 'none', effortHint: 'Not sent through OpenRouter.',
  },
  {
    id: 'opencode_zen', label: 'OpenCode Zen', sub: 'pay as you go', name: 'OpenCode Zen', base: 'https://opencode.ai/inference',
    secret: { label: 'API key', placeholder: 'sk-…', hint: 'From the OpenCode console.' },
    models: gatewayModels('claude-*, gpt-* and gemini-* use their native APIs; other models use Chat Completions.'),
    effort: 'some', effortHint: 'Sent to claude-*, gpt-* and gemini-* models.',
  },
  {
    id: 'opencode_go', label: 'OpenCode Go', sub: 'subscription', name: 'OpenCode Go', base: 'https://opencode.ai/inference/go',
    secret: { label: 'API key', placeholder: 'sk-…', hint: 'A key with an OpenCode Go subscription.' },
    models: gatewayModels('Open models such as GLM, Kimi, DeepSeek and Qwen.'),
    effort: 'some', effortHint: 'Sent to claude-*, gpt-* and gemini-* models.',
  },
  {
    id: 'openscale', label: 'OpenScale', sub: 'openscale.so', name: 'OpenScale', base: 'https://api.openscale.so',
    secret: { label: 'API key', placeholder: '' },
    models: gatewayModels('claude-* models use the Anthropic API.'),
    effort: 'some', effortHint: 'Sent to claude-* models.',
  },
  {
    id: 'orcarouter', label: 'OrcaRouter', sub: 'orcarouter.ai', name: 'OrcaRouter', base: 'https://api.orcarouter.ai',
    secret: { label: 'API key', placeholder: '' },
    models: gatewayModels('orcarouter/auto picks a model per request.'),
    effort: 'none', effortHint: 'Not sent through OrcaRouter.',
  },
  {
    id: 'crowllm', label: 'CrowLLM', sub: 'crowllm.com', name: 'CrowLLM', base: 'https://crowllm.com',
    secret: { label: 'API key', placeholder: '' },
    models: gatewayModels('claude-* models use the Anthropic API.'),
    effort: 'some', effortHint: 'Sent to claude-* models.',
  },
  {
    id: 'experiential', label: 'Experiential', sub: 'experientiallabs.ai', name: 'Experiential', base: 'https://api.experientiallabs.ai',
    secret: { label: 'API key', placeholder: '' },
    models: gatewayModels('claude-* models use the Anthropic API.'),
    effort: 'some', effortHint: 'Sent to claude-* models.',
  },
  {
    id: 'openai_compat', label: 'OpenAI-compatible', sub: 'vLLM · Ollama · others', name: 'Local vLLM', base: null,
    secret: { label: 'API key', placeholder: '', optional: true },
    models: { placeholder: 'qwen3-coder, llama-3.3-70b', hint: 'Comma separated. Leave empty to load the list when it is short.' },
    effort: 'none', effortHint: 'Not sent to OpenAI-compatible servers.',
  },
  {
    id: 'echo', label: 'Echo', sub: 'offline testing', name: 'Echo', base: null, secret: null,
    models: { placeholder: '', hint: '' },
    effort: 'none',
  },
]

export const KIND: Record<ProviderKind, KindInfo> = Object.fromEntries(KINDS.map((k) => [k.id, k])) as Record<ProviderKind, KindInfo>

export const kindLabel = (k: string) => KIND[k as ProviderKind]?.label ?? k
