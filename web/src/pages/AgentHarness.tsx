import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ArrowDown, ArrowUp, Lock, Plus, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { patch, type Agent, type Harness, type PolicyAction, type PolicyRule } from '../api'
import { ErrorText, Field, Input, Panel, Segmented, cx } from '../components/ui'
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
        <div className="grid grid-cols-[1fr_380px] items-start gap-6">
          <div className="flex flex-col gap-6">
            <ContextPanel agent={agent} h={h} set={set} />
          </div>
          <div className="flex flex-col gap-6">
            <PolicyPanel agent={agent} h={h} set={set} />
            <ApprovalsPanel agent={agent} h={h} set={set} />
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

function ContextPanel({ agent, h, set }: PanelProps) {
  const at = h.compact_at ?? agent.harness_defaults.compact_at
  return (
    <Panel title={t('harness.context')} bodyClass="flex flex-col gap-4 p-4">
      <div className="grid grid-cols-[1fr_auto] gap-4">
        <Field label={t('harness.window')} hint={t('harness.windowHint', { model: agent.model, n: agent.harness_defaults.context_window.toLocaleString() })}>
          <Input mono inputMode="numeric" value={h.context_window?.toLocaleString() ?? ''} placeholder={agent.harness_defaults.context_window.toLocaleString()} onChange={(e) => set({ context_window: num(e.target.value) })} />
        </Field>
        <Field label={t('harness.compactAt')}>
          <Segmented value={String(at)} onChange={(v) => set({ compact_at: Number(v) })} options={COMPACT_AT.map((x) => ({ id: String(x), label: `${Math.round(x * 100)}%` }))} />
        </Field>
      </div>
      <p className="text-[12.5px] leading-relaxed text-fg-3">{t('harness.compactBody', { pct: Math.round(at * 100) })}</p>
    </Panel>
  )
}

/** Tool names offered when writing a rule; any name can be typed. */
const TOOLS = ['*', 'bash', 'read_file', 'write_file', 'edit_file', 'glob', 'grep', 'browser', 'computer', 'mcp', 'send_email', 'memory', 'long_term_memory', 'session_history', 'create_computer', 'destroy_computer']
const ACTIONS: PolicyAction[] = ['allow', 'ask', 'deny']
const actionTone: Record<PolicyAction, string> = { allow: 'text-fg-2 border-line-strong', ask: 'text-warn border-warn/60', deny: 'text-err border-err/60' }

function ActionSelect({ value, onChange }: { value: PolicyAction; onChange: (a: PolicyAction) => void }) {
  return (
    <select value={value} onChange={(e) => onChange(e.target.value as PolicyAction)} className={cx('h-[24px] cursor-pointer rounded-[4px] border bg-transparent px-1.5 font-mono text-[11.5px] outline-none', actionTone[value])}>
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
      <div className="grid grid-cols-[118px_1fr_auto_auto]">
        <span className={cx(cell, 'label-caps bg-surface/40')}>{t('harness.tool')}</span>
        <span className={cx(cell, 'label-caps bg-surface/40')}>{t('harness.matches')}</span>
        <span className={cx(cell, 'label-caps bg-surface/40')}>{t('harness.actionCol')}</span>
        <span className={cx(cell, 'bg-surface/40')} />
        {rules.map((r, i) => (
          <div key={i} className="contents">
            <span className={cell}>
              <input list="gx-tools" value={r.tool} onChange={(e) => edit(i, { tool: e.target.value.trim() })} className="w-full min-w-0 bg-transparent font-mono text-[12.5px] outline-none" />
            </span>
            <span className={cell}>
              <input value={r.pattern} placeholder="*" onChange={(e) => edit(i, { pattern: e.target.value })} className="w-full min-w-0 bg-transparent font-mono text-[12.5px] text-fg-2 outline-none placeholder:text-fg-3" />
            </span>
            <span className={cell}>
              <ActionSelect value={r.action} onChange={(action) => edit(i, { action })} />
            </span>
            <span className={cx(cell, 'gap-1 text-fg-3')}>
              <button type="button" disabled={i === 0} onClick={() => move(i, -1)} className="cursor-pointer hover:text-fg disabled:opacity-30" title={t('harness.up')}>
                <ArrowUp size={13} />
              </button>
              <button type="button" disabled={i === rules.length - 1} onClick={() => move(i, 1)} className="cursor-pointer hover:text-fg disabled:opacity-30" title={t('harness.down')}>
                <ArrowDown size={13} />
              </button>
              <button type="button" onClick={() => setRules(rules.filter((_, k) => k !== i))} className="cursor-pointer hover:text-err" title={t('common.delete')}>
                <X size={13} />
              </button>
            </span>
          </div>
        ))}
        <span className={cx(cell, 'col-span-2 text-[12.5px] text-fg-2')}>{t('harness.everythingElse')}</span>
        <span className={cell}>
          <ActionSelect value={h.policy_default ?? 'allow'} onChange={(a) => set({ policy_default: a })} />
        </span>
        <span className={cx(cell, 'text-fg-3')}>
          <Lock size={13} />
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

function ApprovalsPanel({ h, set }: PanelProps) {
  return (
    <Panel title={t('harness.approvals')}>
      <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
        <div>
          <p className="text-[14px]">{t('harness.timeout')}</p>
          <p className="text-[12.5px] text-fg-3">{t('harness.timeoutSub')}</p>
        </div>
        <div className="flex w-[110px] items-center gap-2">
          <Input mono inputMode="numeric" value={h.approval_timeout_mins ?? ''} placeholder="30" onChange={(e) => set({ approval_timeout_mins: num(e.target.value) })} />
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
