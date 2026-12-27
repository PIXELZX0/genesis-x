// Thin client for the Genesis X REST API. Types mirror the server's JSON.
import type { ProviderKind } from './providers'
import { getRemote, request } from './server'

export class ApiError extends Error {
  constructor(public status: number, message: string) {
    super(message)
  }
}

export async function api<T = unknown>(path: string, init: { method?: string; body?: unknown } = {}): Promise<T> {
  const res = await request(path, {
    method: init.method ?? (init.body === undefined ? 'GET' : 'POST'),
    headers: init.body === undefined ? undefined : { 'content-type': 'application/json' },
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
  })
  const text = await res.text()
  const data = text ? JSON.parse(text) : null
  if (!res.ok) {
    // The vault closed (or was never opened) for this sign-in: show its lock screen.
    if (res.status === 423) window.dispatchEvent(new Event('gx:vault-locked'))
    throw new ApiError(res.status, data?.error ?? res.statusText)
  }
  return data as T
}

export const post = <T = unknown>(path: string, body: unknown = {}) => api<T>(path, { method: 'POST', body })
export const patch = <T = unknown>(path: string, body: unknown) => api<T>(path, { method: 'PATCH', body })
export const put = <T = unknown>(path: string, body: unknown) => api<T>(path, { method: 'PUT', body })
export const del = <T = unknown>(path: string) => api<T>(path, { method: 'DELETE' })

export interface Uploaded {
  id: string
  name: string
  media_type: string
  size: number
}

/** Uploads a file to a chat, reporting progress from 0 to 1. */
export function uploadAttachment(sessionId: string, file: File, onProgress: (p: number) => void): { done: Promise<Uploaded>; abort: () => void } {
  const xhr = new XMLHttpRequest()
  const done = new Promise<Uploaded>((resolve, reject) => {
    const remote = getRemote()
    xhr.open('POST', `${remote?.base ?? ''}/api/sessions/${sessionId}/attachments?name=${encodeURIComponent(file.name)}`)
    if (remote) xhr.setRequestHeader('authorization', `Bearer ${remote.token}`)
    else xhr.withCredentials = true
    xhr.setRequestHeader('content-type', file.type || 'application/octet-stream')
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress(e.loaded / e.total)
    xhr.onload = () => {
      let data: { error?: string } | null = null
      try {
        data = JSON.parse(xhr.responseText)
      } catch {
        /* not JSON */
      }
      if (xhr.status >= 200 && xhr.status < 300) resolve(data as Uploaded)
      else reject(new ApiError(xhr.status, data?.error ?? (xhr.status === 413 ? 'The file is too large.' : xhr.statusText)))
    }
    xhr.onerror = () => reject(new ApiError(0, 'The upload failed.'))
    xhr.onabort = () => reject(new ApiError(0, 'aborted'))
    xhr.send(file)
  })
  return { done, abort: () => xhr.abort() }
}

/** `GET /api/system/signup`: who may create an account (system administrators). */
export interface SignupSettings {
  allow_signup: boolean
  /** GX_ALLOW_SIGNUP, which applies until a system administrator chooses. */
  default: boolean
  set: boolean
  updated_at: string | null
  updated_by: string | null
  pending_invites: number
  invite_orgs: number
}

/** `GET /api/system/files`: how large chat files may be. */
export interface FileLimits {
  max_attachment_mb: number
  max_attachment_bytes: number
  default_mb: number
  limit_mb: number
  max_per_message: number
}

/** 1536 -> "1.5 KB". */
export function fileSize(n: number) {
  if (n < 1024) return `${n} B`
  const units = ['KB', 'MB', 'GB']
  let v = n / 1024
  let u = 0
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024
    u++
  }
  return `${v.toFixed(1)} ${units[u]}`
}

export type OrgRole = 'owner' | 'admin' | 'member'

export interface Me {
  id: string
  name: string
  email: string
  is_superadmin: boolean
  default_image: string
  desktop_image: string
  kali_image: string
  kali_desktop_image: string
  orgs: { id: string; name: string; role: OrgRole; teams: { id: string; name: string; role: string }[] }[]
}

export interface Vm {
  id: string
  org_id: string
  team_id: string | null
  node_id: string | null
  node_name: string | null
  name: string
  /** `host`: the whole node is this computer. */
  kind: 'container' | 'host'
  image: string | null
  cpus: number
  memory_mb: number
  status: 'creating' | 'running' | 'stopped' | 'error' | string
  error: string | null
  created_by_name: string | null
  created_by_agent: string | null
  created_by_agent_name: string | null
  created_at: string
  agents: { id: string; name: string }[]
  can_manage?: boolean
  recent_tool_calls?: { tool: string; agent: string; is_error: boolean; at: string; duration_ms: number | null; session_id: string; summary: string }[]
}

export interface Perms {
  vm_select: boolean
  vm_create: boolean
  vm_destroy: boolean
  /** Add MCP servers to itself; change or remove only those it added. */
  mcp_add?: boolean
  /** Make schedules that run itself; change or delete only those it made. */
  schedules?: boolean
  /** Save new logins in the vault (generated passwords, passkeys it creates). */
  vault_save?: boolean
}

export interface Agent {
  id: string
  org_id: string
  team_id: string | null
  name: string
  description: string
  system_prompt: string
  /** On a model rule, credential_id and model are the rule's first. */
  credential_id: string | null
  model: string
  model_rule_id: string | null
  model_rule: { id: string; name: string } | null
  effort: string | null
  tools: string[]
  permissions: Perms
  created_by: string | null
  created_at: string
  vms: { id: string; name: string; status: string; is_default: boolean; node: string | null }[]
  provider: { name: string; kind: string } | null
  /** Organization mail server the Email tool sends through. */
  mail_server_id: string | null
  mail_server: { name: string; from_address: string } | null
  last_active: string | null
  status: 'running' | 'idle'
  can_manage?: boolean
  /** What it looks like: one of CHARACTERS (components/Character.tsx). */
  character: string
  /** '#rrggbb'; null is the character's own colour. */
  character_color: string | null
  harness: Harness
  /** What the runtime uses for fields left unset. */
  harness_defaults: {
    context_window: number
    /** Where the window comes from when the agent leaves it empty. */
    context_window_source: 'provider' | 'guess'
    max_output: number | null
    compact_at: number
    max_turns: number
  }
  usage_today: { input_tokens: number; output_tokens: number }
  usage_week: { input_tokens: number; cache_read_tokens: number; cache_write_tokens: number }
}

/** Per-agent harness settings; unset fields use the defaults. */
export interface Harness {
  context_window?: number
  compact_at?: number
  /** Send the model long tool results compressed; unset means on. */
  compress_results?: boolean
  /** Agents with the shell may run scripts that call their tools; unset means on. */
  scripts?: boolean
  policy?: PolicyRule[]
  policy_default?: PolicyAction
  approval_timeout_mins?: number
  unattended?: 'wait' | 'deny'
  fallbacks?: Fallback[]
  max_turns?: number
  session_tokens?: number
  daily_tokens?: number
  /** Library skills the agent sees; unset means all published skills. */
  skills?: string[]
  skill_writes?: 'off' | 'draft' | 'publish'
  delegation?: Delegation
  /** Set when the agent may write to other agents (message). */
  messaging?: { agents?: string[] }
  memory_review?: 'off' | 'suggest' | 'auto'
  /** Turn hard sessions into skills once they go quiet, as skill_writes allows. */
  skill_review?: boolean
  cache_ttl?: '5m' | '1h'
}

/** Set when the agent may hand tasks to subagents. */
export interface Delegation {
  agents?: string[]
  max_turns?: number
  session_tokens?: number
}

export interface Skill {
  id: string
  name: string
  description: string
  status: 'active' | 'draft'
  source: 'person' | 'agent' | 'import'
  author: string | null
  author_kind: 'person' | 'agent'
  pending: { agent: string | null; at: string; body?: string; description?: string } | null
  use_count: number
  last_used_at: string | null
  created_at: string
  updated_at: string
  agent_count: number
  chars: number
  /** Set on a skill the agent learned from a hard session (skill review): that session. */
  learned_from: string | null
}

export interface SkillDetail extends Skill {
  body: string
  agents: { id: string; name: string; all: boolean }[]
  can_edit: boolean
}

/** Another provider and model tried when the agent's own fails. */
export interface Fallback {
  credential_id: string
  model: string
}

export type PolicyAction = 'allow' | 'ask' | 'deny'

/** A tool policy rule: the first rule whose tool and pattern match decides. */
export interface PolicyRule {
  tool: string
  pattern: string
  action: PolicyAction
}

export interface Approval {
  id: string
  agent: { id: string; name: string; team_id?: string | null }
  session: { id: string; kind: string; title: string; started_by: string | null }
  /** `tool`: approve or deny a call. `secret`: the agent asks for a login or API key
   * (request_secret). `takeover`: the agent hands a computer's screen to a person
   * (request_takeover). Older servers leave it out. */
  kind?: 'tool' | 'secret' | 'takeover'
  /** takeover: the computer whose screen is handed over. */
  vm?: { id: string; name: string | null } | null
  /** secret: the vault item given; never the secret itself. */
  result?: { name?: string; kind?: string; existing?: boolean } | null
  tool_call_id: string
  tool: string
  input: Record<string, unknown>
  rule: string
  status: 'pending' | 'approved' | 'denied' | 'expired'
  note: string | null
  decided_by: string | null
  decided_at: string | null
  created_at: string
  expires_at: string
  can_decide: boolean
}

export interface Compaction {
  id: number
  /** The model sees the summary instead of every message before this one. */
  through_message_id: number
  summary: string
  tokens_before: number
  tokens_after: number
  fallback: boolean
  created_at?: string
}

export interface Provider {
  id: string
  name: string
  kind: ProviderKind
  base_url: string | null
  region: string | null
  key_hint: string | null
  models: string[]
  created_at: string
  agent_count: number
  embeds: boolean
  /** Whether agents can run on it; Voyage AI and ElevenLabs only embed or transcribe, TypeSafe only decides. */
  chats: boolean
  transcribes: boolean
  transcribes_live: boolean
  speaks: boolean
  /** Whether it serves System One models, for the routers of model rules, and the one to start with (null: your own). */
  decides: boolean
  decision_model: string | null
  limits: UseLimits
  /** The plugin a provider of kind `plugin` comes from. */
  plugin?: { id: string; name: string; enabled: boolean; provider: string; title: string; missing: boolean } | null
}

/** A provider that a plugin installed for the whole organization offers. */
export interface PluginProvider {
  plugin_id: string
  plugin: string
  provider: string
  title: string
  description: string | null
  api: 'chat' | 'responses' | 'anthropic' | 'gemini'
  /** Null when everyone has an address of their own: then it is asked for. */
  base_url: string | null
  key: { label: string | null; placeholder: string | null; help: string | null; required: boolean }
  models: string[]
  lists_models: boolean
}

/** How much a provider may be used, as an admin set it; unset fields have no limit. */
export interface UseLimits {
  requests_per_minute?: number
  tokens_per_minute?: number
  /** Over the last 24 hours. */
  requests_per_day?: number
  max_concurrent?: number
  /** Longest a call waits for room, in seconds. */
  max_wait_secs?: number
}

export const DEFAULT_MAX_WAIT_SECS = 300

/** A way out of a router, with which requests go there. */
export interface RuleRoute {
  name: string
  description: string
}

/** What a node of a model rule does. Its wires leave from: start `out`, model `fail` and `limit`, split `0`, `1`, …, router `0`, `1`, … and `else` */
export type RuleNodeKind =
  | { type: 'start' }
  | ({ type: 'model' } & Fallback)
  /** Each conversation gets one branch by weight. At a limit: use another branch, or wait for this one. */
  | { type: 'split'; weights: number[]; on_limit: 'next' | 'wait' }
  /** A System One model picks a route for each run; `else` when none is likely enough (0 to 1) or it did not decide. */
  | ({ type: 'router'; instructions: string; routes: RuleRoute[]; min_probability: number; on_limit: 'next' | 'wait' } & Fallback)
export type RuleNode = { id: string; x: number; y: number } & RuleNodeKind
export interface RuleEdge {
  from: string
  port: string
  to: string
}
export interface RuleGraph {
  nodes: RuleNode[]
  edges: RuleEdge[]
}

/** Models agents run on instead of one: requests follow the wires of its graph. */
export interface ModelRule {
  id: string
  name: string
  graph: RuleGraph
  /** Those requests can reach, the first one first. */
  models: (Fallback & { provider: string; kind: ProviderKind })[]
  agent_count: number
}

export interface UsageTally {
  requests: number
  input_tokens: number
  output_tokens: number
  cache_read_tokens: number
}

export type QuotaWindowKind = 'five_hour' | 'daily' | 'weekly' | 'monthly' | 'other'

/** What a provider says is left (ChatGPT/Codex, OpenCode Go, Venice). */
export interface ProviderQuota {
  windows: { kind: QuotaWindowKind; minutes?: number; used_percent: number; resets_at?: string; limited: boolean }[]
  balances: { currency: string; amount: number; resets_at?: string }[]
  plan?: string
}

/** A provider's use counted from Genesis X's own calls, and its own limits when it reports them. */
export interface ProviderUsage {
  id: string
  kind: ProviderKind
  usage: { five_hours: UsageTally; week: UsageTally; month: UsageTally }
  quota: ProviderQuota | null
  quota_error: string | null
  checked_at: string | null
  /** Genesis X's own calls right now and in the last minute, held to the provider's `limits`. */
  load?: { running: number; waiting: number; minute_requests: number; minute_tokens: number }
}

/** The providers agents can run on (react-query `select`). */
export const chatProviders = (ps: Provider[]) => ps.filter((p) => p.chats !== false)

/** A list of models longer than this has no first one worth starting with: it is in the order of the alphabet, and holds every kind of model. */
const LONG_LIST = 60

/** The model to start with on a provider; '' leaves the choice to the person. */
export const firstModel = (p?: Provider) => (p && p.models.length <= LONG_LIST ? (p.models[0] ?? '') : '')

/** Those the nodes of a model rule can use: to run agents on or to route with. */
export const ruleProviders = (ps: Provider[]) => ps.filter((p) => p.chats !== false || p.decides)

export type SmtpSecurity = 'starttls' | 'tls' | 'none'

/** SMTP settings as the server returns them; the password is never sent back. */
export interface SmtpSettings {
  host: string
  port: number
  security: SmtpSecurity
  username: string | null
  has_password: boolean
  from_address: string
  from_name: string | null
}

export interface MailServer extends SmtpSettings {
  id: string
  name: string
  /** Addresses and domains agents may send to; empty allows any. */
  allowed_recipients: string[]
  created_at: string
  agent_count: number
  /** The mailbox this server was made for, and the mail host it is on. */
  mailbox: string | null
  mail_host: { id: string; name: string; kind: MailHostKind } | null
  /** Where agents read the mailbox over IMAP; null when they cannot. */
  imap: { host: string; port: number; security: SmtpSecurity } | null
}

export type MailHostKind = 'mailcow' | 'mailu'

/** A mail server whose admin API Genesis X creates mailboxes through. */
export interface MailHost {
  id: string
  name: string
  kind: MailHostKind
  url: string
  smtp_host: string
  smtp_port: number
  smtp_security: 'starttls' | 'tls'
  created_at: string
  mailboxes: number
}

export interface MailDomain {
  domain: string
  active: boolean
}

export type SystemEmail = { public_url: string } & ({ configured: false } | ({ configured: true; updated_at: string } & SmtpSettings))

export interface MailTest {
  ok: boolean
  /** Reading tests: how many folders the login sees. */
  folders?: number
  to?: string
  latency_ms?: number
  error?: string
}

export interface Invite {
  id: string
  email: string
  role: OrgRole
  invited_by: string | null
  created_at: string
  expires_at: string
  expired: boolean
}

export interface Memory {
  name: string
  description: string
  content: string
  session_id: string | null
  updated_at: string
  /** Embedded by the organization's current embedding model. */
  indexed: boolean
  /** Similarity (semantic) or share of query words found (keyword); search results only. */
  score: number | null
}

export interface MemoryList {
  total: number
  items: Memory[]
  search: 'semantic' | 'keyword' | null
  note: string | null
  /** "<provider kind>:<model>" of the organization's embedding model, if any. */
  embedding: string | null
}

export interface EmbeddingConfig {
  credential_id: string | null
  model: string | null
  provider: { id: string; name: string; kind: string } | null
  /** Default embedding model per provider kind (null: none suggested). */
  defaults: Record<string, string | null>
}

/** The organization's speech-to-text model (`/api/orgs/{org}/speech`). */
export interface SpeechConfig {
  enabled: boolean
  /** Whether people see their words while they speak; otherwise they record. */
  live: boolean
  credential_id: string | null
  model: string | null
  live_model: string | null
  language: string | null
  provider: { id: string; name: string; kind: string } | null
  defaults: Record<string, { model: string | null; live_model: string | null }>
  /** Text to speech; servers before 1.1.1 send none. */
  voice?: VoiceConfig
}

export interface VoiceConfig {
  enabled: boolean
  credential_id: string | null
  model: string | null
  /** null: the model's default voice. */
  voice: string | null
  provider: { id: string; name: string; kind: string } | null
  defaults: Record<string, { model: string | null }>
  max_chars: number
}

export interface Team {
  id: string
  name: string
  max_vms: number | null
  max_agents: number | null
  vm_count: number
  agent_count: number
  members: { user_id: string; name: string; role: string }[]
}

export interface Member {
  user_id: string
  name: string
  email: string
  role: OrgRole
  teams: { id: string; name: string; role: string }[]
  last_active: string | null
}

export interface SessionSummary {
  id: string
  kind: string
  title: string
  status: string
  error: string | null
  created_by: string | null
  input_tokens: number
  output_tokens: number
  cache_read_tokens?: number
  created_at: string
  updated_at: string
  /** Search results only: matching messages and where they matched. */
  matches?: number
  snippets?: { message_id: number; role: string; text: string }[]
}

export interface LongTermMemory {
  content: string
  updated_at: string | null
  max: number
}

export type ToolResultPart = { type: 'text'; text: string } | { type: 'image'; media_type: string; data: string } | { type: 'file'; id: string; name: string; media_type: string; size: number }
export type Block =
  | { type: 'text'; text: string }
  | { type: 'image'; media_type: string; data: string }
  | { type: 'tool_use'; id: string; name: string; input: Record<string, unknown> }
  | { type: 'tool_result'; tool_use_id: string; content: ToolResultPart[]; is_error: boolean }
  | { type: 'file'; id: string; name: string; media_type: string; size: number; path?: string; computer?: string; error?: string }
  | { type: 'opaque'; provider: string; raw: unknown }

export interface ChatMessage {
  id: number
  role: 'user' | 'assistant'
  content: Block[]
}

/** A tool call a script made; `parent` is the script's call. */
export interface ScriptCall {
  parent: string
  id: string
  name: string
  about: string
  is_error?: boolean
  /** Null while it runs, or when the run stopped before it ended. */
  duration_ms?: number | null
}

/** Where a message call went: an agent's conversation, or another session; `agent` names it. */
export interface AgentMessageCall {
  tool_call_id: string
  session: string | null
  agent: string
  kind?: 'agent' | 'session'
}

export interface SessionDetail {
  id: string
  agent: { id: string; name: string; model: string; model_rule?: string | null }
  kind: string
  /** Started by the caller: a chat of theirs reads as one conversation with the agent. */
  mine: boolean
  title: string
  status: string
  error: string | null
  input_tokens: number
  output_tokens: number
  cache_read_tokens: number
  cache_write_tokens: number
  created_at: string
  result: string | null
  messages: ChatMessage[]
  compactions: Compaction[]
  approvals: Approval[]
  /** Messages sent while a run was going, not yet read by the agent. */
  inbox: SteerItem[]
  /** Subagents this session started with delegate_task. */
  children: SubagentRun[]
  /** Set on a subagent's session: the session that started it. */
  parent: { id: string; agent: string; title: string; limits: { tools: string[]; max_turns: number; session_tokens?: number } | null } | null
  tool_calls: { id: string; vm: string | null; duration_ms: number | null; started_at: string }[]
  script_calls?: ScriptCall[]
  /** Set on a fork: the session it was copied from (id null once that is deleted). */
  forked_from: { id: string | null; title: string | null; message_id: number; /** The last message it copied; its own start after it. */ copied_through?: number | null } | null
  /** Set when people talk to the agent in this session from Telegram, Slack or a plugin's channel. */
  channel: { kind: 'telegram' | 'slack' | 'plugin'; name: string; service?: string } | null
  /** message calls to other agents and sessions (and message_agent calls before them), and where they went. */
  agent_messages?: AgentMessageCall[]
  /** Set on a conversation between two agents: the agent that writes in it. */
  peer?: { id: string; name: string } | null
  /** Set on an agent's session for a chat room. */
  room?: { id: string; name: string } | null
  /** The goal and steps the agent set with update_plan. */
  plan?: Plan | null
  /** What filled the model's context on the latest request. */
  context?: ContextBreakdown | null
}

export type ContextPartId = 'system' | 'instructions' | 'skills' | 'memory' | 'tools' | 'summary' | 'messages' | 'tool_results'

/** What filled the model's context window on a request (server: runtime/context.rs).
 *  Token counts are the runtime's estimate, about four characters a token. */
export interface ContextBreakdown {
  model: string
  window: number
  /** Share of the window at which the conversation is compacted. */
  compact_at: number
  parts: { id: ContextPartId; tokens: number }[]
  /** The largest tool definitions. */
  tools: { name: string; tokens: number }[]
  tool_count: number
  used: number
  /** Tokens saved by compressing tool results (absent on older sessions). */
  compressed?: number
  /** Kept free so compaction can run before the window is full. */
  buffer: number
  free: number
  /** Prompt tokens the provider counted for that request. */
  reported_input_tokens?: number
  at: string
}

export type PlanStatus = 'pending' | 'in_progress' | 'done' | 'blocked'
export interface Plan {
  goal: string
  steps: { title: string; status: PlanStatus; note?: string; /** The delegate_task call working on it. */ call?: string }[]
}

export type ArtifactKind = 'html' | 'markdown' | 'svg' | 'mermaid' | 'react' | 'code'
export type ArtifactShare = 'private' | 'org' | 'public'

/** An artifact as lists show it (`GET /api/orgs/{org}/artifacts`, `/api/sessions/{id}/artifacts`). */
export interface ArtifactInfo {
  id: string
  /** The agent's name for it in its conversation. */
  slug: string
  title: string
  kind: ArtifactKind
  language: string | null
  version: number
  agent: { id: string | null; name: string }
  session_id: string | null
  owner: { id: string; name: string | null } | null
  share: ArtifactShare
  /** Set while anyone with the link may open it. */
  share_url: string | null
  created_at: string
  updated_at: string
  /** For a session's artifacts: the version each tool call made. */
  calls?: Record<string, number>
}

export interface ArtifactDetail extends ArtifactInfo {
  can_manage: boolean
  can_open_session: boolean
  session_title: string | null
  versions: { version: number; action: 'create' | 'update' | 'rewrite'; title: string; tool_call_id: string | null; created_at: string }[]
}

export interface ArtifactVersion {
  version: number
  title: string
  kind: ArtifactKind
  language: string | null
  content: string
  action: string
  created_at: string
}

export interface SteerItem {
  id: number
  content: Block[]
  interrupt: boolean
  created_at: string
}

export interface SubagentRun {
  id: string
  tool_call_id: string | null
  agent: string
  status: string
  error: string | null
  tokens: number
  turns: number
}

export interface NodeInfo {
  id: string
  name: string
  labels: Record<string, string>
  provider: string | null
  capacity: { cpus?: number; memory_mb?: number; vms?: number }
  version: string | null
  status: string
  last_seen_at: string | null
  used: { cpus: number; memory_mb: number }
  vm_count: number
  features?: string[]
  /** The computer this node is, when it is used whole. */
  host_computer?: { id: string; name: string; status: string } | null
}

export interface Overview {
  agents: number
  vms_total: number
  vms_running: number
  nodes_total: number
  nodes_online: number
  runs_today: number
  tokens_today: number
  runs: { session_id: string; agent: string; kind: string; title: string; status: string; updated_at: string }[]
  usage: { date: string; tokens: number }[]
  nodes: { id: string; name: string; status: string; capacity: NodeInfo['capacity']; vm_count: number }[]
}

export interface Schedule {
  id: string
  agent_id: string
  agent: string
  name: string
  cron: string
  prompt: string
  enabled: boolean
  next_run_at: string | null
  last_run_at: string | null
  last_session_id: string | null
  last_status: string | null
  /** Made by the agent itself (with the schedules permission). */
  made_by_agent?: boolean
}

export interface Webhook {
  id: string
  agent_id: string
  agent: string
  name: string
  prompt_template: string
  enabled: boolean
  created_at: string
  url: string
}

export interface Automation {
  schedules: Schedule[]
  webhooks: Webhook[]
  runs: { session_id: string; agent: string; kind: string; title: string; status: string; updated_at: string; tokens: number }[]
}

export interface ApiKey {
  id: string
  name: string
  prefix: string
  scopes: string[]
  owner: string
  created_at: string
  last_used_at: string | null
  expires_at: string | null
}

export interface AuditEntry {
  id: number
  actor_type: string
  actor: string
  action: string
  target: string
  source: string
  at: string
}

export interface McpServer {
  id: string
  name: string
  transport: 'stdio' | 'http'
  command: string | null
  args: string[]
  url: string | null
  has_env: boolean
  /** Added by the agent itself (with the mcp_add permission). */
  added_by_agent?: boolean
  /** How it signs in: OAuth, headers (http) or env (stdio), or not at all. */
  auth?: 'oauth' | 'headers' | 'env' | 'none'
  /** The OAuth authorization server's host. */
  oauth_issuer?: string | null
  /** Set when renewing the OAuth token failed: someone must sign in again. */
  oauth_error?: string | null
}

/** What a connection test found out (POST /api/agents/{id}/mcp/test). */
export interface McpProbe {
  ok: boolean
  auth: 'none' | 'headers' | 'env' | 'oauth' | 'bearer' | 'basic' | 'unknown'
  status?: number | null
  server_name?: string | null
  server_version?: string | null
  tools?: number | null
  error?: string | null
  headers_refused?: boolean
  /** The computer a stdio server was started on. */
  computer?: string | null
  redirect_uri?: string
  oauth?: {
    server: { issuer: string; authorization_endpoint: string; token_endpoint: string; registration_endpoint?: string | null }
    resource: string
    scopes: string[]
    registration: 'metadata_document' | 'dynamic' | 'manual'
  } | null
}

export interface SessionListItem {
  id: string
  agent_id: string
  agent: string
  kind: string
  title: string
  status: string
  created_by: string | null
  updated_at: string
  /** Started by the caller. */
  mine: boolean
}

/** What an install-script install reports about updates (see gx_proto::update). */
export type UpdateInfo = {
  channel: string
  auto_update: boolean
  schedule: string | null
  state: 'running' | 'done' | 'failed' | 'current' | null
  from: string | null
  to: string | null
  at: string | null
  message: string | null
  /** Unix seconds of a request the host has not picked up yet. */
  requested_at: number | null
}
export type NodeUpdate = { id: string; name: string; status: string; version: string | null; update: UpdateInfo | null; newer: boolean; can_update: boolean }
export type Updates = {
  version: string
  channel: string
  managed: boolean
  update: UpdateInfo | null
  latest: { version: string; url: string; published_at: string | null } | null
  newer: boolean
  checked_at: string
  check_error: string | null
  log: string[]
  nodes: NodeUpdate[]
}

export interface PluginVar {
  name: string
  required: boolean
}

/** A plugin as its repository lists it. */
export interface CatalogPlugin {
  name: string
  version: string | null
  description: string
  author: string | null
  homepage: string | null
  category: string | null
  skills: { name: string; description: string }[]
  mcp: { name: string; transport: string }[]
  /** Channels the plugin adds (people talk to the agent from them). */
  channels?: { name: string; title: string; transport: string }[]
  /** Command hooks it runs on the agent's computer before or after tool calls. */
  hooks?: PluginHook[]
  /** Model providers it offers, once it is installed for the whole organization. */
  providers?: { name: string; title: string }[]
  /** An HTTP API it adds, once it is installed for the whole organization. */
  api?: PluginApi | null
  panel?: PluginPanel | null
  vars: PluginVar[]
  files?: number
  size?: number
  digest?: string
  /** Hosted in another GitHub repository; its contents are read on install. */
  external?: string
  /** Why the plugin cannot be installed. */
  error?: string
  installed_on: { id: string; name: string }[]
  /** Installed for the whole organization: every agent has it. */
  installed_for_org?: boolean
}

export interface PluginRepo {
  id: string
  source: string
  url: string
  is_default: boolean
  name: string
  description: string
  plugins: CatalogPlugin[]
  synced_at: string | null
  error: string | null
  created_at: string
}

/** The HTTP API a plugin adds. `base_url`, `vm_id` and `open` are there for the organization's copy. */
export interface PluginApi {
  title?: string | null
  description?: string | null
  /** Its server runs on a computer an admin picks (`vm_id`). */
  needs_computer: boolean
  routes: { method: string; path: string; description?: string; access: 'member' | 'admin' | 'public'; open?: boolean }[]
  base_url?: string
  vm_id?: string | null
}

export interface PluginHook {
  event: string
  matcher: string | null
}

/** A plugin installed on an agent, or for the whole organization (`scope` org). */
export interface InstalledPlugin {
  id: string
  scope?: 'agent' | 'org'
  repo_id: string | null
  source: string
  name: string
  version: string | null
  description: string
  digest: string
  enabled: boolean
  installed_at: string
  updated_at: string
  skills: { name: string; description: string }[]
  mcp: { name: string; transport: string }[]
  /** Channels the plugin adds (people talk to the agent from them). */
  channels?: { name: string; title: string; transport: string }[]
  hooks?: PluginHook[]
  /** Model providers it offers, once it is installed for the whole organization. */
  providers?: { name: string; title: string }[]
  /** An HTTP API it adds, once it is installed for the whole organization. */
  api?: PluginApi | null
  panel?: PluginPanel | null
  vars: (PluginVar & { set: boolean })[]
  update: { version: string | null } | null
  repo_removed: boolean
}

export interface VaultPasskey {
  id: string
  rp_id: string
  credential_id: string
  user_handle: string
  user_name: string
  display_name: string
  created_at: string
  last_used_at: string | null
}

/** A vault item, never with its secrets (see `POST /api/vault/{id}/reveal`). */
export interface VaultItem {
  id: string
  kind: 'login' | 'api_key'
  name: string
  username?: string | null
  sites?: string[]
  /** The environment variable an API key reaches commands as. */
  env_name?: string | null
  has_secret?: boolean
  has_totp?: boolean
  notes?: string
  scope: 'personal' | 'team' | 'org'
  team_id?: string | null
  team_name?: string | null
  created_by?: string | null
  created_by_agent?: { id: string; name: string | null } | null
  created_at?: string
  updated_at?: string
  last_used_at?: string | null
  can_manage: boolean
  passkeys?: VaultPasskey[]
  agents?: { id: string; name: string }[]
  /** Given to an agent, but someone else's personal item: only its name shows. */
  hidden?: boolean
}

/** An S3-compatible bucket connection. The secret key never comes back. */
export interface Bucket {
  id: string
  name: string
  team_id: string | null
  endpoint: string
  region: string
  bucket: string
  prefix: string
  path_style: boolean
  access_key_id: string
  created_at: string
  checked_at: string | null
  last_error: string | null
  can_manage: boolean
  /** Agents given it one by one. */
  agent_count: number
  /** What every agent of the organization (or of its team) may do with it. */
  agents_access: 'none' | 'read' | 'write'
  /** Chat files from earlier releases still being moved out of it into the database. */
  chat_files: number
}

/** A file an agent saved to a bucket with the s3 tool. */
export interface SavedFile {
  bucket_id: string
  bucket: string
  key: string
  agent_id: string | null
  agent: string
  note: string
  size: number
  saved_at: string
}

/** A copy of a file or folder from one computer to another. */
export interface Transfer {
  id: string
  from: string
  to: string
  from_path: string
  to_path: string
  is_dir: boolean | null
  size: number | null
  done: number
  status: 'running' | 'done' | 'failed'
  error: string | null
  result_path: string | null
  created_at: string
  finished_at: string | null
}

export interface BucketTest {
  ok: boolean
  read: boolean
  write: boolean
  entries: number
  latency_ms: number
  error: string | null
}

export interface BucketListing {
  prefix: string
  folders: string[]
  objects: { key: string; size: number; modified: string; saved_by: string | null; note: string | null }[]
  next: string | null
}

export interface AgentBuckets {
  buckets: { id: string; name: string; bucket: string; access: 'read' | 'write'; team_id: string | null }[]
  /** Buckets every agent gets. */
  all_agents: { id: string; name: string; bucket: string; access: 'read' | 'write'; team_id: string | null }[]
  available: { id: string; name: string; bucket: string; prefix: string; team_id: string | null }[]
  can_manage: boolean
}

/** A custom widget an agent made for the signed-in person (widgets.rs). */
export interface CustomWidget {
  id: string
  org_id: string
  name: string
  description: string
  layout: import('./components/widget/Widget').WidgetLayout
  /** The components its agent built it from; `layout` has them drawn already. */
  components?: string[]
  data: Record<string, unknown>
  agent: { id: string; name: string | null; character: string | null; character_color: string | null } | null
  session_id: string | null
  /** A command on the agent's computer whose JSON output becomes `data`. */
  refresh: { command: string; every_minutes: number | null; next_at: string | null; computer: { id: string; name: string | null } | null } | null
  data_updated_at: string
  last_error: string | null
  created_at: string
  updated_at: string
}

/** A part widgets are built from: built in, or one an agent made for the signed-in person (widget_components.rs). */
export interface WidgetComponent {
  /** Null for a built-in one. */
  id: string | null
  name: string
  description: string
  builtin: boolean
  props: Record<string, { type: string; description?: string; required?: boolean; default?: unknown; options?: string[] }>
  body: Record<string, unknown>
  /** Its example, drawn. */
  preview: { layout: import('./components/widget/Widget').WidgetLayout; data: Record<string, unknown>; family: import('./components/widget/Widget').Family } | null
  agent: CustomWidget['agent']
  session_id: string | null
  /** The person's widgets that use it (in the list only). */
  widgets?: { id: string; name: string }[]
}

/** One session of a person's conversation with an agent (`GET /api/agents/{id}/thread`). */
export interface ThreadSession {
  id: string
  title: string
  status: string
  created_at: string
  /** A fork: it starts with a copy of messages from another session. */
  forked: boolean
}

export interface ThreadPage {
  sessions: ThreadSession[]
  has_more: boolean
}

/** CSS and HTML for the whole panel, and for single pages by their path, as an organization's own theme stores them. */
export interface LookFiles {
  css?: string | null
  html?: string | null
  pages?: Record<string, { css?: string | null; html?: string | null }>
}

/** The same as the panel shows it (`GET /api/orgs/{org}/look`). `base` is where the HTML's pictures are. */
export interface ServedFiles {
  css: string | null
  html: string | null
  base: string | null
}

export interface ServedLook extends ServedFiles {
  id?: string
  /** The plugin it is from. */
  plugin?: string | null
  pages: (ServedFiles & { path: string })[]
}

/** A page a plugin adds. */
export interface PanelPage {
  plugin: string
  name: string
  title: string
  description: string | null
  icon: string | null
  /** Listed in the navigation. */
  menu: boolean
  /** Can be put on the dashboard. */
  block: boolean
  height: number | null
  src: string
}

export interface PanelLook {
  /** Null for the panel's own look. */
  theme: ServedLook | null
  changes: ServedLook[]
  pages: PanelPage[]
}

export interface ThemeInfo {
  /** `builtin:light`, `own:<id>`, `plugin:<plugin>/<name>`. */
  id: string
  kind: 'builtin' | 'own' | 'plugin'
  name: string
  description?: string | null
  plugin?: string
  /** The colours it sets, by the name after `--color-`. */
  colors: Record<string, string>
  html?: boolean
  pages?: string[]
}

export interface ThemeList {
  themes: ThemeInfo[]
  /** The signed-in person's choice; null for the organization's. */
  chosen: string | null
  org_theme: string | null
}

/** What a plugin adds to the panel, once it is installed for the whole organization. */
export interface PluginPanel {
  themes: { name: string; title: string }[]
  pages: { name: string; title: string }[]
  /** The pages it changes; `*` for all. */
  changes: string[]
}

export interface DashboardLayout {
  main: string[]
  side: string[]
  /** The box to give an agent a task from. */
  composer: boolean
}
