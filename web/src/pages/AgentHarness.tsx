import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { patch, type Agent, type Harness } from '../api'
import { ErrorText, Field, Input, Panel, Segmented } from '../components/ui'
import { t } from '../i18n'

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
          <div className="flex flex-col gap-6" />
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
