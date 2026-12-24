import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ArrowDown, ArrowUp, Plus, X } from 'lucide-react'
import { useState } from 'react'
import { chatProviders, del, post, put, type Fallback, type ModelRule, type Provider } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { Choice } from './Choice'
import { useModelRules } from './ModelPicker'
import { ModelSelect } from './NewAgent'
import { Button, ErrorText, Field, IconButton, Input, Modal, Panel, RowMenu, Select, Table, Tag, Td, Th } from './ui'

/** As the server allows. */
const MAX_MODELS = 10
const MAX_WEIGHT = 100

const share = (weight: number, all: { weight: number }[]) => Math.round((100 * weight) / Math.max(1, all.reduce((n, m) => n + m.weight, 0)))

/** The organization's model rules: named groups of models agents run on instead of one. */
export function ModelRules({ providers, isAdmin }: { providers: Provider[]; isAdmin: boolean }) {
  const qc = useQueryClient()
  const rules = useModelRules()
  const [editing, setEditing] = useState<ModelRule | 'new' | null>(null)
  const remove = useMutation({
    mutationFn: (id: string) => del(`/api/model-rules/${id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['model-rules'] })
      qc.invalidateQueries({ queryKey: ['agents'] })
    },
  })
  const usable = chatProviders(providers)
  if (!rules.data || (rules.data.length === 0 && (!isAdmin || usable.length === 0))) return null

  return (
    <Panel
      className="mt-6"
      title={t('rules.title')}
      action={
        isAdmin && (
          <button type="button" className="hit flex cursor-pointer items-center gap-1.5 text-[12.5px] text-fg-2 hover:text-fg" onClick={() => setEditing('new')}>
            <Plus size={13} /> {t('rules.add')}
          </button>
        )
      }
    >
      <ErrorText error={remove.error} />
      {rules.data.length === 0 ? (
        <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('rules.help')}</p>
      ) : (
        <Table label={t('rules.title')}>
          <thead>
            <tr>
              <Th className="w-[200px]">{t('col.name')}</Th>
              <Th className="w-[170px]">{t('rules.use')}</Th>
              <Th>{t('col.models')}</Th>
              <Th className="w-[70px]">{t('col.agents')}</Th>
              <Th className="w-[60px]" />
            </tr>
          </thead>
          <tbody>
            {rules.data.map((r) => (
              <tr key={r.id}>
                <Td>
                  <div className="truncate">{r.name}</div>
                </Td>
                <Td className="text-fg-2">
                  <div className="truncate">{t(r.strategy === 'order' ? 'rules.order' : 'rules.balance')}</div>
                </Td>
                <Td>
                  <span className="flex min-w-0 flex-wrap gap-1 py-2">
                    {r.models.map((m, i) => (
                      <Tag key={i} className="max-w-full gap-1.5">
                        <span className="truncate" title={`${m.provider} · ${m.model}`}>
                          {m.model}
                        </span>
                        <span className="text-fg-3">{r.strategy === 'order' ? i + 1 : `${share(m.weight, r.models)}%`}</span>
                      </Tag>
                    ))}
                    {r.models.length === 0 && <Tag tone="warn">{t('rules.empty')}</Tag>}
                  </span>
                </Td>
                <Td className="font-mono text-[12.5px]">{r.agent_count}</Td>
                <Td>
                  {isAdmin && (
                    <span className="flex justify-end">
                      <RowMenu
                        label={`${r.name}: ${t('common.more')}`}
                        items={[
                          { label: t('common.edit'), onClick: () => setEditing(r) },
                          { label: t('common.delete'), danger: true, onClick: () => confirm(t('rules.deleteConfirm', { name: r.name })) && remove.mutate(r.id) },
                        ]}
                      />
                    </span>
                  )}
                </Td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
      {editing && <RuleModal rule={editing === 'new' ? null : editing} providers={usable} onClose={() => setEditing(null)} />}
    </Panel>
  )
}

type Entry = Fallback & { weight: number }

function RuleModal({ rule, providers, onClose }: { rule: ModelRule | null; providers: Provider[]; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const blank = (p: Provider): Entry => ({ credential_id: p.id, model: p.models[0] ?? '', weight: 1 })
  const [name, setName] = useState(rule?.name ?? '')
  const [strategy, setStrategy] = useState(rule?.strategy ?? 'order')
  const [onLimit, setOnLimit] = useState(rule?.on_limit ?? 'next')
  const [models, setModels] = useState<Entry[]>(rule?.models.length ? rule.models.map(({ credential_id, model, weight }) => ({ credential_id, model, weight })) : [blank(providers[0])])
  const edit = (i: number, p: Partial<Entry>) => setModels(models.map((m, k) => (k === i ? { ...m, ...p } : m)))
  const move = (i: number, to: number) => {
    const next = [...models]
    next.splice(to, 0, ...next.splice(i, 1))
    setModels(next)
  }
  /** Another model of the same provider if it has one that is not in the rule yet. */
  const add = () => {
    const inRule = (p: Provider, model: string) => models.some((m) => m.credential_id === p.id && m.model === model)
    const last = providers.find((p) => p.id === models.at(-1)?.credential_id)
    for (const p of last ? [last, ...providers.filter((p) => p !== last)] : providers) {
      const model = p.models.find((m) => !inRule(p, m))
      if (model) return setModels([...models, { credential_id: p.id, model, weight: 1 }])
    }
    setModels([...models, { ...blank(last ?? providers[0]), model: '' }])
  }
  const save = useMutation({
    mutationFn: () => {
      const body = { name: name.trim(), strategy, on_limit: onLimit, models }
      return rule ? put(`/api/model-rules/${rule.id}`, body) : post(`/api/orgs/${org.id}/model-rules`, body)
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['model-rules'] })
      qc.invalidateQueries({ queryKey: ['agents'] })
      qc.invalidateQueries({ queryKey: ['agent'] })
      onClose()
    },
  })
  const ready = !!name.trim() && models.length > 0 && models.every((m) => m.model.trim())

  return (
    <Modal
      title={rule ? t('rules.edit') : t('rules.add')}
      subtitle={t('rules.modalSub')}
      onClose={onClose}
      width={680}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!ready || save.isPending} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <Field label={t('common.name')}>
        <Input value={name} maxLength={64} onChange={(e) => setName(e.target.value)} placeholder={t('rules.namePh')} autoFocus />
      </Field>
      <Field group label={t('rules.use')}>
        <div className="flex flex-col gap-2 sm:flex-row">
          <Choice title={t('rules.order')} sub={t('rules.orderSub')} active={strategy === 'order'} onClick={() => setStrategy('order')} />
          <Choice title={t('rules.balance')} sub={t('rules.balanceSub')} active={strategy === 'balance'} onClick={() => setStrategy('balance')} />
        </div>
      </Field>
      <Field group label={t('col.models')} hint={strategy === 'balance' ? t('rules.weightHint') : undefined}>
        <div className="divide-y divide-line rounded-ui border border-line">
          {models.map((m, i) => {
            const provider = providers.find((p) => p.id === m.credential_id)
            return (
              <div key={i} className="flex flex-wrap items-center gap-3 px-3 py-2.5 md:flex-nowrap">
                <span className="w-3 shrink-0 font-mono text-[12px] text-fg-3">{i + 1}</span>
                <div className="min-w-0 max-md:flex-1 md:w-[170px] md:shrink-0">
                  <Select aria-label={`${t('common.provider')} ${i + 1}`} value={m.credential_id} onChange={(e) => edit(i, { credential_id: e.target.value, model: providers.find((p) => p.id === e.target.value)?.models[0] ?? '' })}>
                    {providers.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </Select>
                </div>
                <div className="min-w-0 flex-1 max-md:order-last max-md:basis-full">
                  <ModelSelect provider={provider} value={m.model} onChange={(model) => edit(i, { model })} />
                </div>
                {strategy === 'balance' ? (
                  <span className="flex shrink-0 items-center gap-2">
                    <span className="w-[72px]">
                      <Input
                        mono
                        type="number"
                        min={1}
                        max={MAX_WEIGHT}
                        aria-label={`${t('rules.weight')} ${i + 1}`}
                        value={m.weight || ''}
                        onChange={(e) => edit(i, { weight: Math.min(MAX_WEIGHT, Math.max(0, Math.floor(Number(e.target.value) || 0))) })}
                        onBlur={() => m.weight < 1 && edit(i, { weight: 1 })}
                      />
                    </span>
                    <span className="w-9 text-right font-mono text-[12px] text-fg-3">{share(m.weight, models)}%</span>
                  </span>
                ) : (
                  <span className="flex shrink-0 items-center gap-1">
                    <IconButton type="button" disabled={i === 0} title={t('rules.up')} aria-label={`${t('rules.up')} ${i + 1}`} onClick={() => move(i, i - 1)}>
                      <ArrowUp size={14} />
                    </IconButton>
                    <IconButton type="button" disabled={i === models.length - 1} title={t('rules.down')} aria-label={`${t('rules.down')} ${i + 1}`} onClick={() => move(i, i + 1)}>
                      <ArrowDown size={14} />
                    </IconButton>
                  </span>
                )}
                <button type="button" disabled={models.length === 1} onClick={() => setModels(models.filter((_, k) => k !== i))} className="hit cursor-pointer text-fg-3 hover:text-err disabled:pointer-events-none disabled:opacity-30" title={t('common.delete')} aria-label={`${t('common.delete')} ${i + 1}`}>
                  <X size={14} />
                </button>
              </div>
            )
          })}
          {models.length < MAX_MODELS && (
            <button type="button" onClick={add} className="flex w-full cursor-pointer items-center gap-2 px-3 py-2.5 text-[13px] text-fg-2 hover:text-fg">
              <Plus size={14} /> {t('rules.addModel')}
            </button>
          )}
        </div>
      </Field>
      <Field group label={t('rules.onLimit')} hint={t('rules.onLimitHint')}>
        <div className="flex flex-col gap-2 sm:flex-row">
          <Choice title={t('rules.next')} sub={t('rules.nextSub')} active={onLimit === 'next'} onClick={() => setOnLimit('next')} />
          <Choice title={t('rules.wait')} sub={t('rules.waitSub')} active={onLimit === 'wait'} onClick={() => setOnLimit('wait')} />
        </div>
      </Field>
      <ErrorText error={save.error} />
    </Modal>
  )
}
