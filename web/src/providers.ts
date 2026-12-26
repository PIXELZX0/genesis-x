/** Provider kinds the server supports (gx_llm::ProviderKind), with what each needs. */
import type { PluginProvider } from './api'
import { t } from './i18n'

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
  | 'venice'
  | 'openai'
  | 'vercel'
  | 'subq'
  | 'groq'
  | 'cerebras'
  | 'deepseek'
  | 'moonshot'
  | 'zai'
  | 'canopywave'
  | 'coralbricks'
  | 'openai_compat'
  | 'voyage'
  | 'elevenlabs'
  | 'cohere'
  | 'dashscope'
  | 'typesafe'
  | 'plugin'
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
  /** Set for providers agents cannot chat with: what they are for instead. */
  only?: 'embeddings' | 'speech' | 'decisions'
  /** Not a choice of its own under Add provider: Echo is for tests, and plugins' providers are listed by name. */
  hidden?: boolean
}

const gatewayModels = (extra: string) => ({
  placeholder: t('prov.optionalList'),
  hint: `${t('prov.gatewayHint')} ${extra}`.trim(),
})

/** Built per call so the strings follow the current language. */
export const kinds = (): KindInfo[] => [
  {
    id: 'anthropic', label: 'Anthropic', sub: t('prov.sub.anthropic'), name: 'Anthropic · prod', base: 'https://api.anthropic.com',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-ant-…' },
    models: { placeholder: '', hint: t('prov.anthropic.models') },
    effort: 'all',
  },
  {
    id: 'openai', label: 'OpenAI', sub: t('prov.sub.openai'), name: 'OpenAI', base: 'https://api.openai.com',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-…', hint: t('prov.openai.secretHint') },
    models: gatewayModels(t('prov.openai.models')),
    effort: 'all',
  },
  {
    id: 'gemini', label: 'Google Gemini', sub: t('prov.sub.gemini'), name: 'Gemini', base: 'https://generativelanguage.googleapis.com/v1beta',
    secret: { label: t('prov.apiKey'), placeholder: 'AIza…', hint: t('prov.gemini.secretHint') },
    models: { placeholder: t('prov.optionalList'), hint: t('prov.gemini.models') },
    effort: 'all', effortHint: t('prov.gemini.effort'),
  },
  {
    id: 'chatgpt_codex', label: 'ChatGPT', sub: t('prov.sub.chatgpt'), name: 'ChatGPT', base: null,
    secret: {
      label: t('prov.tokens'), placeholder: '{ "tokens": { "access_token": "…", "refresh_token": "…" } }', multiline: true,
      hint: t('prov.chatgpt.secretHint'),
    },
    models: { placeholder: t('prov.optionalList'), hint: t('prov.chatgpt.models') },
    effort: 'all', effortHint: t('prov.chatgpt.effort'),
  },
  {
    id: 'vertex', label: 'Vertex AI', sub: t('prov.sub.vertex'), name: 'Vertex · prod', base: null,
    secret: {
      label: t('prov.credentials'), placeholder: '{ "type": "service_account", "project_id": "…", "private_key": "…" }', multiline: true,
      hint: t('prov.vertex.secretHint'),
    },
    region: { placeholder: 'global', hint: t('prov.vertex.region') },
    models: { placeholder: t('prov.optionalList'), hint: t('prov.vertex.models') },
    effort: 'all',
  },
  {
    id: 'bedrock', label: 'Amazon Bedrock', sub: 'AWS', name: 'Bedrock', base: null,
    secret: {
      label: t('prov.credentials'), placeholder: 'ABSK… or AKIA…:secret',
      hint: t('prov.bedrock.secretHint'),
    },
    region: { placeholder: 'us-east-1', hint: t('prov.bedrock.region') },
    models: { placeholder: 'us.anthropic.claude-sonnet-5-5-v1:0', hint: t('prov.bedrock.models') },
    effort: 'none', effortHint: t('prov.notSent', { name: 'Bedrock' }),
  },
  {
    id: 'openrouter', label: 'OpenRouter', sub: 'openrouter.ai', name: 'OpenRouter', base: 'https://openrouter.ai/api',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-or-…' },
    models: { placeholder: 'anthropic/claude-sonnet-5.5, openai/gpt-5.5', hint: t('prov.openrouter.models') },
    effort: 'none', effortHint: t('prov.notSentThrough', { name: 'OpenRouter' }),
  },
  {
    id: 'opencode_zen', label: 'OpenCode Zen', sub: t('prov.sub.zen'), name: 'OpenCode Zen', base: 'https://opencode.ai/inference',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-…', hint: t('prov.zen.secretHint') },
    models: gatewayModels(t('prov.zen.models')),
    effort: 'some', effortHint: t('prov.effortThree'),
  },
  {
    id: 'opencode_go', label: 'OpenCode Go', sub: t('prov.sub.go'), name: 'OpenCode Go', base: 'https://opencode.ai/inference/go',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-…', hint: t('prov.go.secretHint') },
    models: gatewayModels(t('prov.go.models')),
    effort: 'some', effortHint: t('prov.effortThree'),
  },
  {
    id: 'openscale', label: 'OpenScale', sub: 'openscale.so', name: 'OpenScale', base: 'https://api.openscale.so',
    secret: { label: t('prov.apiKey'), placeholder: '' },
    models: gatewayModels(t('prov.claudeNative')),
    effort: 'some', effortHint: t('prov.effortClaude'),
  },
  {
    id: 'orcarouter', label: 'OrcaRouter', sub: 'orcarouter.ai', name: 'OrcaRouter', base: 'https://api.orcarouter.ai',
    secret: { label: t('prov.apiKey'), placeholder: '' },
    models: gatewayModels(t('prov.orca.models')),
    effort: 'none', effortHint: t('prov.notSentThrough', { name: 'OrcaRouter' }),
  },
  {
    id: 'crowllm', label: 'CrowLLM', sub: 'crowllm.com', name: 'CrowLLM', base: 'https://crowllm.com',
    secret: { label: t('prov.apiKey'), placeholder: '' },
    models: gatewayModels(t('prov.claudeNative')),
    effort: 'some', effortHint: t('prov.effortClaude'),
  },
  {
    id: 'experiential', label: 'Experiential', sub: 'experientiallabs.ai', name: 'Experiential', base: 'https://api.experientiallabs.ai',
    secret: { label: t('prov.apiKey'), placeholder: '' },
    models: gatewayModels(t('prov.claudeNative')),
    effort: 'some', effortHint: t('prov.effortClaude'),
  },
  {
    id: 'venice', label: 'Venice', sub: t('prov.sub.venice'), name: 'Venice', base: 'https://api.venice.ai/api',
    secret: { label: t('prov.apiKey'), placeholder: '', hint: t('prov.venice.secretHint') },
    models: gatewayModels(t('prov.venice.models')),
    effort: 'none', effortHint: t('prov.notSentThrough', { name: 'Venice' }),
  },
  {
    id: 'vercel', label: 'Vercel AI Gateway', sub: 'vercel.com', name: 'Vercel', base: 'https://ai-gateway.vercel.sh',
    secret: { label: t('prov.apiKey'), placeholder: 'vck_…', hint: t('prov.vercel.secretHint') },
    models: { placeholder: 'anthropic/claude-sonnet-5, google/gemini-3.1-pro-preview', hint: t('prov.vercel.models') },
    effort: 'none', effortHint: t('prov.notSentThrough', { name: 'Vercel AI Gateway' }),
  },
  {
    id: 'subq', label: 'SubQ', sub: t('prov.sub.subq'), name: 'SubQ', base: 'https://api.subq.ai',
    secret: { label: t('prov.apiKey'), placeholder: '', hint: t('prov.subq.secretHint') },
    models: gatewayModels(t('prov.subq.models')),
    effort: 'all', effortHint: t('prov.effortLowHighMax'),
  },
  {
    id: 'groq', label: 'Groq', sub: 'groq.com', name: 'Groq', base: 'https://api.groq.com/openai',
    secret: { label: t('prov.apiKey'), placeholder: 'gsk_…', hint: t('prov.groq.secretHint') },
    models: gatewayModels(t('prov.toolModels')),
    effort: 'none', effortHint: t('prov.notSent', { name: 'Groq' }),
  },
  {
    id: 'cerebras', label: 'Cerebras', sub: 'cerebras.ai', name: 'Cerebras', base: 'https://api.cerebras.ai',
    secret: { label: t('prov.apiKey'), placeholder: 'csk-…', hint: t('prov.cerebras.secretHint') },
    models: gatewayModels(t('prov.toolModels')),
    effort: 'none', effortHint: t('prov.notSent', { name: 'Cerebras' }),
  },
  {
    id: 'deepseek', label: 'DeepSeek', sub: 'deepseek.com', name: 'DeepSeek', base: 'https://api.deepseek.com',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-…', hint: t('prov.deepseek.secretHint') },
    models: gatewayModels(t('prov.reasoningBack')),
    effort: 'all',
  },
  {
    id: 'moonshot', label: 'Moonshot (Kimi)', sub: 'moonshot.ai', name: 'Kimi', base: 'https://api.moonshot.ai',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-…', hint: t('prov.moonshot.secretHint') },
    models: gatewayModels(t('prov.reasoningBack')),
    effort: 'all', effortHint: t('prov.effortLowHighMax'),
  },
  {
    id: 'zai', label: 'Z.ai (GLM)', sub: 'z.ai', name: 'GLM', base: 'https://api.z.ai/api/paas/v4',
    secret: { label: t('prov.apiKey'), placeholder: '', hint: t('prov.zai.secretHint') },
    models: { placeholder: 'glm-5.4, glm-5.3-flash', hint: t('prov.zai.models') },
    effort: 'all', effortHint: t('prov.effortLowHighMax'),
  },
  {
    id: 'canopywave', label: 'Canopy Wave', sub: 'canopywave.com', name: 'Canopy Wave', base: 'https://inference.canopywave.io',
    secret: { label: t('prov.apiKey'), placeholder: '', hint: t('prov.canopywave.secretHint') },
    models: { placeholder: 'moonshotai/kimi-k2.6, zai/glm-5.3', hint: `${t('prov.gatewayHint')} ${t('prov.toolModels')}` },
    effort: 'none', effortHint: t('prov.notSentThrough', { name: 'Canopy Wave' }),
  },
  {
    id: 'coralbricks', label: 'Coral Bricks', sub: 'coralbricks.ai', name: 'Coral Bricks', base: 'https://inference.coralbricks.ai',
    secret: { label: t('prov.apiKey'), placeholder: 'cb_…', hint: t('prov.coralbricks.secretHint') },
    models: gatewayModels(t('prov.coralbricks.models')),
    effort: 'all', effortHint: t('prov.coralbricks.effort'),
  },
  {
    id: 'openai_compat', label: 'OpenAI-compatible', sub: t('prov.sub.compat'), name: t('prov.compat.name'), base: null,
    secret: { label: t('prov.apiKey'), placeholder: '', optional: true },
    models: { placeholder: 'qwen3-coder, llama-3.3-70b', hint: t('prov.compat.models') },
    effort: 'none', effortHint: t('prov.compat.effort'),
  },
  {
    id: 'voyage', label: 'Voyage AI', sub: t('prov.sub.voyage'), name: 'Voyage AI', base: 'https://api.voyageai.com',
    secret: { label: t('prov.apiKey'), placeholder: 'pa-…', hint: t('prov.voyage.secretHint') },
    models: { placeholder: '', hint: '' },
    effort: 'none', only: 'embeddings',
  },
  {
    id: 'elevenlabs', label: 'ElevenLabs', sub: t('prov.sub.elevenlabs'), name: 'ElevenLabs', base: 'https://api.elevenlabs.io',
    secret: { label: t('prov.apiKey'), placeholder: 'sk_…', hint: t('prov.elevenlabs.secretHint') },
    models: { placeholder: '', hint: '' },
    effort: 'none', only: 'speech',
  },
  {
    id: 'cohere', label: 'Cohere', sub: t('prov.sub.cohere'), name: 'Cohere', base: 'https://api.cohere.com',
    secret: { label: t('prov.apiKey'), placeholder: '', hint: t('prov.cohere.secretHint') },
    models: { placeholder: '', hint: '' },
    effort: 'none', only: 'speech',
  },
  {
    id: 'dashscope', label: 'DashScope', sub: t('prov.sub.dashscope'), name: 'Qwen', base: 'https://dashscope-intl.aliyuncs.com',
    secret: { label: t('prov.apiKey'), placeholder: 'sk-…', hint: t('prov.dashscope.secretHint') },
    models: { placeholder: '', hint: '' },
    effort: 'none', only: 'speech',
  },
  {
    id: 'typesafe', label: 'TypeSafe', sub: t('prov.sub.typesafe'), name: 'TypeSafe', base: 'https://api.typesafe.ai',
    secret: { label: t('prov.apiKey'), placeholder: '', hint: t('prov.typesafe.secretHint') },
    models: { placeholder: '', hint: '' },
    effort: 'none', only: 'decisions',
  },
  {
    id: 'plugin', label: t('prov.plugin'), sub: '', name: '', base: null, secret: null,
    models: { placeholder: '', hint: '' },
    effort: 'some', hidden: true,
  },
  {
    id: 'echo', label: 'Echo', sub: t('prov.sub.echo'), name: 'Echo', base: null, secret: null,
    models: { placeholder: '', hint: '' },
    effort: 'none', hidden: true,
  },
]

export const kindInfo = (k: ProviderKind): KindInfo => kinds().find((x) => x.id === k)!

export const kindLabel = (k: string) => kinds().find((x) => x.id === k)?.label ?? k

/** What a provider is called by its make: the kind, or the title its plugin gives it. */
export const providerLabel = (p: { kind: string; plugin?: { title: string } | null }) => p.plugin?.title ?? kindLabel(p.kind)

/** The Add provider form of a provider a plugin offers. */
export const pluginKind = (p: PluginProvider): KindInfo => ({
  id: 'plugin',
  label: p.title,
  sub: t('prov.fromPlugin', { name: p.plugin }),
  name: p.title,
  base: p.base_url,
  secret: { label: p.key.label ?? t('prov.apiKey'), placeholder: p.key.placeholder ?? '', hint: p.key.help ?? undefined, optional: !p.key.required },
  models: p.models.length
    ? { placeholder: p.models.join(', '), hint: t('prov.plugin.models') }
    : { placeholder: t('prov.optionalList'), hint: t(p.lists_models ? 'prov.compat.models' : 'prov.plugin.typeModels') },
  effort: 'some',
})
