import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowDown, ArrowUp, Lock, Plus, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { api, patch, type Agent, type Fallback, type Harness, type PolicyAction, type PolicyRule, type Provider, chatProviders } from '../api'
import { AgentCharacter } from '../components/Character'
import { ModelSelect } from '../components/NewAgent'
import { HooksPanel } from './AgentHooks'
import { useOrg } from '../ctx'
import { compact } from '../format'
import { ErrorText, Field, Input, Panel, Segmented, Select, Toggle, cx } from '../components/ui'
import { t, tr } from '../i18n'

export const HARNESS_FORM = 'agent-harness'

const COMPACT_AT = [0.5, 0.6, 0.75, 0.9]

/** The Harness tab: how the runtime manages this agent's context, models and tools. */
export function HarnessTab({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const [h, setH] = useState<Harness>(agent.harness)
  useEffect(() => setH(agent.harness), [agent])
  const ro = !agent.can_manage
  const save = useMutation({
    mutationFn: () => patch(`/api/agents/${agent.id}`, { harness: h }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['agent', agent.id] }),
  })
  const set = (p: Partial<Harness>) => setH({ ...h, ...p })

  return (
    <form
      id={HARNESS_FORM}
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <fieldset disabled={ro} className="contents">
        <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
          <div className="flex flex-col gap-6">
            <ContextPanel agent={agent} h={h} set={set} />
            <FallbacksPanel agent={agent} h={h} set={set} />
            <BudgetsPanel agent={agent} h={h} set={set} />
            <HooksPanel agent={agent} />
            <CachePanel agent={agent} h={h} set={set} />
          </div>
          <div className="flex flex-col gap-6">
            <PolicyPanel agent={agent} h={h} set={set} />
            <ApprovalsPanel agent={agent} h={h} set={set} />
            <SubagentsPanel agent={agent} h={h} set={set} />
            <MessagingPanel agent={agent} h={h} set={set} />
          </div>
        </div>
      </fieldset>
      <div className="mt-4">
        <ErrorText error={save.error} />
        {save.isSuccess && !save.isPending && <p className="text-[13px] text-ok">{t('agent.saved')}</p>}
      </div>
    </form>
  )
}

type PanelProps = { agent: Agent; h: Harness; set: (p: Partial<Harness>) => void }

/** Parse a whole number typed with optional separators; empty clears the field. */
export function num(v: string): number | undefined {
  const n = parseInt(v.replace(/[,_\s]/g, ''), 10)
  return Number.isFinite(n) && n > 0 ? n : undefined
}

/** A turn limit: a positive number, or -1 for no limit. */
function TurnsInput({ value, placeholder, onChange }: { value: number | undefined; placeholder: string; onChange: (v: number | undefined) => void }) {
  // Kept as text so a lone "-" survives while -1 is typed.
  const [text, setText] = useState(value?.toString() ?? '')
  useEffect(() => {
    setText((cur) => (cur === '-' && value === undefined ? cur : value?.toString() ?? ''))
  }, [value])
  return (
    <Input
      mono
      value={text}
      placeholder={placeholder}
      onChange={(e) => {
        const v = e.target.value.replace(/[^\d-]/g, '')
        setText(v)
        onChange(v.trim() === '-1' ? -1 : num(v))
      }}
    />
  )
}

function ContextPanel({ agent, h, set }: PanelProps) {
  const at = h.compact_at ?? agent.harness_defaults.compact_at
  return (
    <Panel title={t('harness.context')} bodyClass="flex flex-col gap-4 p-4">
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[1fr_auto]">
        <Field label={t('harness.window')} hint={t(agent.harness_defaults.context_window_source === 'provider' ? 'harness.windowHintProvider' : 'harness.windowHint', { model: agent.model, n: agent.harness_defaults.context_window.toLocaleString() })}>
          <Input mono inputMode="numeric" value={h.context_window?.toLocaleString() ?? ''} placeholder={agent.harness_defaults.context_window.toLocaleString()} onChange={(e) => set({ context_window: num(e.target.value) })} />
        </Field>
        <Field group label={t('harness.compactAt')}>
          <Segmented value={String(at)} onChange={(v) => set({ compact_at: Number(v) })} options={COMPACT_AT.map((x) => ({ id: String(x), label: `${Math.round(x * 100)}%` }))} />
        </Field>
      </div>
      <p className="text-[12.5px] leading-relaxed text-fg-3">{t('harness.compactBody', { pct: Math.round(at * 100) })}</p>
      <div className="flex items-center justify-between gap-4 border-t border-line pt-4">
        <div>
          <p className="text-[14px]">{t('harness.compressResults')}</p>
          <p className="text-[12.5px] leading-relaxed text-fg-3">{t('harness.compressResultsSub')}</p>
        </div>
        <Toggle checked={h.compress_results ?? true} label={t('harness.compressResults')} onChange={(v) => set({ compress_results: v ? undefined : false })} />
      </div>
      <div className="flex items-center justify-between gap-4 border-t border-line pt-4">
        <div>
          <p className="text-[14px]">{t('harness.scripts')}</p>
          <p className="text-[12.5px] leading-relaxed text-fg-3">{t('harness.scriptsSub')}</p>
        </div>
        <Toggle checked={h.scripts ?? true} label={t('harness.scripts')} onChange={(v) => set({ scripts: v ? undefined : false })} />
      </div>
    </Panel>
  )
}

/** Tool names offered when writing a rule; any name can be typed. */
const TOOLS = ['*', 'bash', 'script', 'read_file', 'write_file', 'edit_file', 'glob', 'grep', 'browser', 'computer', 'mcp', 'send_email', 'read_email', 'memory', 'long_term_memory', 'session_history', 'create_computer', 'destroy_computer']
const ACTIONS: PolicyAction[] = ['allow', 'ask', 'deny']
const actionTone: Record<PolicyAction, string> = { allow: 'text-fg-2 border-line-strong', ask: 'text-warn border-warn/60', deny: 'text-err border-err/60' }

function ActionSelect({ value, onChange, label }: { value: PolicyAction; onChange: (a: PolicyAction) => void; label: string }) {
  return (
    <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value as PolicyAction)} className={cx('h-[24px] cursor-pointer rounded-[4px] border bg-transparent px-1.5 font-mono text-[11.5px] pointer-coarse:h-10', actionTone[value])}>
      {ACTIONS.map((a) => (
        <option key={a} value={a} className="bg-surface text-fg">
          {tr('harness.action', a)}
        </option>
      ))}
    </select>
  )
}

function PolicyPanel({ h, set }: PanelProps) {
  const rules = h.policy ?? []
  const setRules = (policy: PolicyRule[]) => set({ policy })
  const edit = (i: number, p: Partial<PolicyRule>) => setRules(rules.map((r, k) => (k === i ? { ...r, ...p } : r)))
  const move = (i: number, d: number) => {
    const next = [...rules]
    ;[next[i], next[i + d]] = [next[i + d], next[i]]
    setRules(next)
  }
  const cell = 'flex items-center gap-2 border-b border-line px-3 py-2'
  return (
    <Panel title={t('harness.policy')}>
      <datalist id="gx-tools">
        {TOOLS.map((x) => (
          <option key={x} value={x} />
        ))}
      </datalist>
      <div className="grid grid-cols-[104px_minmax(0,1fr)_auto] md:grid-cols-[118px_minmax(0,1fr)_auto_auto]">
        <span className={cx(cell, 'label-caps bg-surface/40')}>{t('harness.tool')}</span>
        <span className={cx(cell, 'label-caps bg-surface/40')}>{t('harness.matches')}</span>
        <span className={cx(cell, 'label-caps bg-surface/40')}>{t('harness.actionCol')}</span>
        <span className={cx(cell, 'hidden bg-surface/40 md:flex')} />
        {rules.map((r, i) => (
          <div key={i} className="contents">
            <span className={cell}>
              <input list="gx-tools" aria-label={`${t('harness.tool')} ${i + 1}`} value={r.tool} onChange={(e) => edit(i, { tool: e.target.value.trim() })} className="w-full min-w-0 bg-transparent font-mono text-[12.5px]" />
            </span>
            <span className={cell}>
              <input aria-label={`${t('harness.matches')} ${i + 1}`} value={r.pattern} placeholder="*" onChange={(e) => edit(i, { pattern: e.target.value })} className="w-full min-w-0 bg-transparent font-mono text-[12.5px] text-fg-2 placeholder:text-fg-3" />
            </span>
            <span className={cell}>
              <ActionSelect label={`${t('harness.actionCol')} ${i + 1}`} value={r.action} onChange={(action) => edit(i, { action })} />
            </span>
            <span className={cx(cell, 'gap-2 text-fg-3 max-md:col-span-3 max-md:justify-end max-md:gap-6')}>
              <button type="button" disabled={i === 0} onClick={() => move(i, -1)} className="hit cursor-pointer hover:text-fg disabled:opacity-30" aria-label={t('harness.up')} title={t('harness.up')}>
                <ArrowUp size={13} />
              </button>
              <button type="button" disabled={i === rules.length - 1} onClick={() => move(i, 1)} className="hit cursor-pointer hover:text-fg disabled:opacity-30" aria-label={t('harness.down')} title={t('harness.down')}>
                <ArrowDown size={13} />
              </button>
              <button type="button" onClick={() => setRules(rules.filter((_, k) => k !== i))} className="hit cursor-pointer hover:text-err" aria-label={t('common.delete')} title={t('common.delete')}>
                <X size={13} />
              </button>
            </span>
          </div>
        ))}
        <span className={cx(cell, 'col-span-2 text-[12.5px] text-fg-2')}>{t('harness.everythingElse')}</span>
        <span className={cell}>
          <ActionSelect label={t('harness.everythingElse')} value={h.policy_default ?? 'allow'} onChange={(a) => set({ policy_default: a })} />
        </span>
        <span className={cx(cell, 'hidden text-fg-3 md:flex')}>
          <Lock size={13} aria-hidden />
        </span>
      </div>
      <div className="flex items-center justify-between px-3 py-2.5">
        <button type="button" onClick={() => setRules([...rules, { tool: 'bash', pattern: '', action: 'ask' }])} className="flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
          <Plus size={14} /> {t('harness.addRule')}
        </button>
        <span className="font-mono text-[11px] text-fg-3">{t('harness.firstMatch')}</span>
      </div>
      <p className="border-t border-line px-3 py-2.5 text-[12px] leading-relaxed text-fg-3">{t('harness.policyHelp')}</p>
    </Panel>
  )
}

function CachePanel({ agent, h, set }: PanelProps) {
  const w = agent.usage_week
  const p = w.input_tokens ? w.cache_read_tokens / w.input_tokens : 0
  return (
    <Panel title={t('harness.cache')}>
      <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
        <div>
          <p className="text-[14px]">{t('harness.cacheTtl')}</p>
          <p className="text-[12.5px] text-fg-3">{t('harness.cacheTtlSub')}</p>
        </div>
        <Segmented value={h.cache_ttl ?? '5m'} onChange={(v) => set({ cache_ttl: v === '5m' ? undefined : v })} options={[{ id: '5m', label: t('harness.cache5m') }, { id: '1h', label: t('harness.cache1h') }]} />
      </div>
      <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
        <div className="flex justify-between text-[13px]">
          <span>{t('harness.cacheRead')}</span>
          <span className="font-mono text-[12px] text-fg-2">{w.input_tokens ? `${Math.round(p * 100)}%` : '—'}</span>
        </div>
        <div className="h-[4px] overflow-hidden rounded-full bg-line-strong">
          <div className="h-full rounded-full bg-ok" style={{ width: `${Math.round(p * 100)}%` }} />
        </div>
        <span className="font-mono text-[11.5px] text-fg-3">
          {w.input_tokens ? t('harness.cacheStats', { read: compact(w.cache_read_tokens), input: compact(w.input_tokens), written: compact(w.cache_write_tokens) }) : t('harness.cacheNone')}
        </span>
      </div>
      <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-2">{t('harness.cacheHelp')}</p>
    </Panel>
  )
}

function ApprovalsPanel({ h, set }: PanelProps) {
  return (
    <Panel title={t('harness.approvals')}>
      <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
        <div>
          <p className="text-[14px]">{t('harness.timeout')}</p>
          <p className="text-[12.5px] text-fg-3">{t('harness.timeoutSub')}</p>
        </div>
        <div className="flex w-[110px] items-center gap-2">
          <Input aria-label={t('harness.timeout')} mono inputMode="numeric" value={h.approval_timeout_mins ?? ''} placeholder="30" onChange={(e) => set({ approval_timeout_mins: num(e.target.value) })} />
          <span className="text-[12px] text-fg-3">{t('harness.min')}</span>
        </div>
      </div>
      <div className="flex items-center justify-between gap-4 px-4 py-3">
        <div>
          <p className="text-[14px]">{t('harness.unattended')}</p>
          <p className="text-[12.5px] text-fg-3">{t('harness.unattendedSub')}</p>
        </div>
        <Segmented value={h.unattended ?? 'wait'} onChange={(v) => set({ unattended: v })} options={[{ id: 'wait', label: t('harness.wait') }, { id: 'deny', label: t('harness.deny') }]} />
      </div>
    </Panel>
  )
}

function FallbacksPanel({ agent, h, set }: PanelProps) {
  const { org } = useOrg()
  const providers = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`), select: chatProviders })
  const list = h.fallbacks ?? []
  const setList = (fallbacks: Fallback[]) => set({ fallbacks })
  const edit = (i: number, p: Partial<Fallback>) => setList(list.map((f, k) => (k === i ? { ...f, ...p } : f)))
  const first = providers.data?.[0]
  return (
    <Panel title={t('harness.fallbacks')}>
      {list.map((f, i) => {
        const provider = providers.data?.find((p) => p.id === f.credential_id)
        return (
          <div key={i} className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-3 md:flex-nowrap">
            <span className="w-3 font-mono text-[12px] text-fg-3">{i + 1}</span>
            <div className="min-w-0 max-md:flex-1 md:w-[190px] md:shrink-0">
              <Select aria-label={`${t('common.provider')} ${i + 1}`} value={f.credential_id} onChange={(e) => edit(i, { credential_id: e.target.value, model: providers.data?.find((p) => p.id === e.target.value)?.models[0] ?? '' })}>
                {providers.data?.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </Select>
            </div>
            <div className="min-w-0 flex-1 max-md:order-last max-md:basis-full">
              <ModelSelect provider={provider} value={f.model} onChange={(model) => edit(i, { model })} />
            </div>
            <button type="button" onClick={() => setList(list.filter((_, k) => k !== i))} className="hit cursor-pointer text-fg-3 hover:text-err" title={t('common.delete')}>
              <X size={14} />
            </button>
          </div>
        )
      })}
      <div className="flex items-center justify-between px-4 py-2.5">
        {list.length < 5 && first ? (
          <button type="button" onClick={() => setList([...list, { credential_id: first.id, model: first.models[0] ?? '' }])} className="flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
            <Plus size={14} /> {t('harness.addFallback')}
          </button>
        ) : (
          <span />
        )}
        <span className="font-mono text-[11px] text-fg-3">{t('harness.fallbackWhen')}</span>
      </div>
      {list.length === 0 && <p className="border-t border-line px-4 py-2.5 text-[12px] leading-relaxed text-fg-3">{t(agent.model_rule ? 'harness.fallbackHelpRule' : 'harness.fallbackHelp')}</p>}
    </Panel>
  )
}

function BudgetsPanel({ agent, h, set }: PanelProps) {
  const used = agent.usage_today.input_tokens + agent.usage_today.output_tokens
  const cap = h.daily_tokens
  return (
    <Panel title={t('harness.budgets')}>
      <div className="flex flex-col gap-4 p-4">
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <Field label={t('harness.maxTurns')} hint={t('harness.turnsHint')}>
            <TurnsInput value={h.max_turns} placeholder={String(agent.harness_defaults.max_turns)} onChange={(v) => set({ max_turns: v })} />
          </Field>
          <Field label={t('harness.sessionTokens')}>
            <Input mono inputMode="numeric" value={h.session_tokens?.toLocaleString() ?? ''} placeholder={t('harness.noLimit')} onChange={(e) => set({ session_tokens: num(e.target.value) })} />
          </Field>
          <Field label={t('harness.dailyTokens')}>
            <Input mono inputMode="numeric" value={h.daily_tokens?.toLocaleString() ?? ''} placeholder={t('harness.noLimit')} onChange={(e) => set({ daily_tokens: num(e.target.value) })} />
          </Field>
        </div>
        <div>
          <div className="flex justify-between text-[12.5px]">
            <span className="text-fg-2">{t('harness.today')}</span>
            <span className="font-mono text-fg-2">{cap ? t('harness.usedOf', { used: compact(used), cap: compact(cap) }) : t('harness.used', { used: compact(used) })}</span>
          </div>
          {cap ? (
            <div className="mt-2 h-[4px] overflow-hidden rounded-full bg-line-strong">
              <div className={cx('h-full rounded-full', used >= cap ? 'bg-err' : used >= cap * 0.8 ? 'bg-warn' : 'bg-fg')} style={{ width: `${Math.min(100, (used / cap) * 100)}%` }} />
            </div>
          ) : null}
        </div>
        <p className="text-[12.5px] leading-relaxed text-fg-3">{t('harness.budgetHelp')}</p>
      </div>
    </Panel>
  )
}

function SubagentsPanel({ agent, h, set }: PanelProps) {
  const { org } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const d = h.delegation
  const on = !!d
  const chosen = d?.agents ?? []
  const setD = (p: Partial<NonNullable<Harness['delegation']>>) => set({ delegation: { ...(d ?? {}), ...p } })
  const others = (agents.data ?? []).filter((a) => a.id !== agent.id && !chosen.includes(a.id))
  const name = (id: string) => agents.data?.find((a) => a.id === id)?.name ?? id.slice(0, 8)
  return (
    <Panel title={t('harness.subagents')}>
      <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
        <div>
          <p className="text-[14px]">{t('harness.delegate')}</p>
          <p className="text-[12.5px] text-fg-3">{t('harness.delegateSub')}</p>
        </div>
        <Toggle checked={on} label={t('harness.delegate')} onChange={(v) => set({ delegation: v ? {} : undefined })} />
      </div>
      {on && (
        <>
          <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
            <p className="text-[12px] text-fg-2">{t('harness.delegates')}</p>
            <div className="flex flex-wrap items-center gap-2">
              {chosen.map((id) => (
                <span key={id} className="flex items-center gap-1.5 rounded-[4px] border border-line-strong px-2 py-[3px] text-[12px]">
                  <AgentCharacter id={id} size={18} />
                  {name(id)}
                  <button type="button" aria-label={`${name(id)}: ${t('common.delete')}`} onClick={() => setD({ agents: chosen.filter((x) => x !== id) })} className="hit cursor-pointer text-fg-3 hover:text-err">
                    <X size={12} />
                  </button>
                </span>
              ))}
              {others.length > 0 && (
                <select
                  aria-label={t('common.add')}
                  value=""
                  onChange={(e) => e.target.value && setD({ agents: [...chosen, e.target.value] })}
                  className="h-[24px] cursor-pointer rounded-[4px] bg-transparent px-1 text-[12px] text-fg-2 hover:text-fg pointer-coarse:h-10"
                >
                  <option value="">+ {t('common.add')}</option>
                  {others.map((a) => (
                    <option key={a.id} value={a.id} className="bg-surface text-fg">
                      {a.name}
                    </option>
                  ))}
                </select>
              )}
              {chosen.length === 0 && others.length === 0 && <span className="text-[12px] text-fg-3">{t('harness.onlyItself')}</span>}
            </div>
          </div>
          <div className="grid grid-cols-1 gap-3 border-b sm:grid-cols-2 border-line px-4 py-3">
            <Field label={t('harness.subTurns')} hint={t('harness.turnsHint')}>
              <TurnsInput value={d?.max_turns} placeholder="30" onChange={(v) => setD({ max_turns: v })} />
            </Field>
            <Field label={t('harness.subTokens')}>
              <Input mono inputMode="numeric" value={d?.session_tokens?.toLocaleString() ?? ''} placeholder={t('harness.noLimit')} onChange={(e) => setD({ session_tokens: num(e.target.value) })} />
            </Field>
          </div>
        </>
      )}
      <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('harness.subagentHelp')}</p>
    </Panel>
  )
}

function MessagingPanel({ agent, h, set }: PanelProps) {
  const { org } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const m = h.messaging
  const on = !!m
  const chosen = m?.agents ?? []
  const others = (agents.data ?? []).filter((a) => a.id !== agent.id && !chosen.includes(a.id))
  const name = (id: string) => agents.data?.find((a) => a.id === id)?.name ?? id.slice(0, 8)
  return (
    <Panel title={t('harness.messaging')}>
      <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
        <div>
          <p className="text-[14px]">{t('harness.messageAgents')}</p>
          <p className="text-[12.5px] text-fg-3">{t('harness.messageAgentsSub')}</p>
        </div>
        <Toggle checked={on} label={t('harness.messageAgents')} onChange={(v) => set({ messaging: v ? {} : undefined })} />
      </div>
      {on && (
        <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
          <p className="text-[12px] text-fg-2">{t('harness.messageTargets')}</p>
          <div className="flex flex-wrap items-center gap-2">
            {chosen.map((id) => (
              <span key={id} className="flex items-center gap-1.5 rounded-[4px] border border-line-strong px-2 py-[3px] text-[12px]">
                <AgentCharacter id={id} size={18} />
                {name(id)}
                <button type="button" aria-label={`${name(id)}: ${t('common.delete')}`} onClick={() => set({ messaging: { agents: chosen.filter((x) => x !== id) } })} className="hit cursor-pointer text-fg-3 hover:text-err">
                  <X size={12} />
                </button>
              </span>
            ))}
            {others.length > 0 && (
              <select
                aria-label={t('common.add')}
                value=""
                onChange={(e) => e.target.value && set({ messaging: { agents: [...chosen, e.target.value] } })}
                className="h-[24px] cursor-pointer rounded-[4px] bg-transparent px-1 text-[12px] text-fg-2 hover:text-fg pointer-coarse:h-10"
              >
                <option value="">+ {t('common.add')}</option>
                {others.map((a) => (
                  <option key={a.id} value={a.id} className="bg-surface text-fg">
                    {a.name}
                  </option>
                ))}
              </select>
            )}
            {chosen.length === 0 && <span className="text-[12px] text-fg-3">{others.length ? t('harness.messageNone') : t('harness.messageNoOthers')}</span>}
          </div>
        </div>
      )}
      <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('harness.messagingHelp')}</p>
    </Panel>
  )
}
