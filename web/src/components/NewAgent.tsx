import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { api, post, type Agent, type Provider, type Vm, chatProviders, firstModel } from '../api'
import { useOrg } from '../ctx'
import { Choice, shortImage } from './Choice'
import { ModelPicker, type PickedModel } from './ModelPicker'
import { TeamSelect } from './NewVm'
import { Select } from './Select'
import { Button, Checkbox, ErrorText, Field, Input, Modal, Textarea } from './ui'
import { t, tr } from '../i18n'

const CUSTOM = '__custom'

/** A provider's models, searched by typing; any other id can be typed too. */
export function ModelSelect({ provider, value, onChange }: { provider?: Provider; value: string; onChange: (v: string) => void }) {
  const models = provider?.models ?? []
  // "Other model…" was picked for this provider, and nothing is typed yet.
  const [typing, setTyping] = useState<string | null>(null)
  const custom = value ? !models.includes(value) : !!provider && typing === provider.id
  return (
    <div className="flex gap-2">
      <Select
        mono
        search
        label={t('col.model')}
        value={custom ? CUSTOM : value}
        onChange={(v) => {
          setTyping(v === CUSTOM ? (provider?.id ?? null) : null)
          onChange(v === CUSTOM ? '' : v)
        }}
        own={(id) => t('rules.useId', { id })}
        options={[...models.map((m) => ({ value: m, label: m })), { value: CUSTOM, label: t('model.other') }]}
      />
      {(custom || models.length === 0) && <Input aria-label={t('model.idPlaceholder')} mono value={value} onChange={(e) => onChange(e.target.value)} placeholder={t('model.idPlaceholder')} />}
    </div>
  )
}

export function NewAgentModal({ onClose }: { onClose: () => void }) {
  const { org, me, isAdmin } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const providers = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`), select: chatProviders })
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => api<Vm[]>(`/api/orgs/${org.id}/vms`) })
  const [name, setName] = useState('')
  const [team, setTeam] = useState(isAdmin ? '' : (org.teams[0]?.id ?? ''))
  const [chosen, setChosen] = useState<PickedModel | null>(null)
  const [prompt, setPrompt] = useState('')
  const [source, setSource] = useState<'new' | 'existing'>('new')
  const [picked, setPicked] = useState<string[]>([])

  const first = providers.data?.[0]
  const model = chosen ?? { credential_id: first?.id ?? null, model: firstModel(first), model_rule_id: null }
  const teamVms = (vms.data ?? []).filter((v) => !v.team_id || v.team_id === (team || null))

  const create = useMutation({
    mutationFn: () =>
      post<Agent>(`/api/orgs/${org.id}/agents`, {
        name: name.trim(),
        team_id: team || null,
        ...model,
        system_prompt: prompt,
        ...(source === 'new' ? { new_vm: { name: `${name.trim()}-pc`, cpus: 1, memory_mb: 2048 } } : { vm_ids: picked }),
      }),
    onSuccess: (a) => {
      qc.invalidateQueries({ queryKey: ['agents'] })
      qc.invalidateQueries({ queryKey: ['vms'] })
      qc.invalidateQueries({ queryKey: ['overview'] })
      onClose()
      nav(`/agents/${a.id}`)
    },
  })

  if (providers.data && providers.data.length === 0) {
    return (
      <Modal title={t('common.newAgent')} onClose={onClose} footer={<Button onClick={onClose}>{t('common.close')}</Button>}>
        <p className="text-[14px] text-fg-2">
          {t('newAgent.needProvider')}{' '}
          {isAdmin ? (
            <Link className="text-fg underline underline-offset-4" to="/providers" onClick={onClose}>
              {t('newAgent.addProvider')}
            </Link>
          ) : (
            t('newAgent.askAdmin')
          )}
        </p>
      </Modal>
    )
  }

  const ready = name.trim() && model.credential_id && model.model && (source === 'new' || picked.length > 0)
  return (
    <Modal
      title={t('common.newAgent')}
      subtitle={t('newAgent.subtitle')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!ready || create.isPending} onClick={() => create.mutate()}>
            {t('newAgent.create')}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('common.name')}>
          <Input mono value={name} onChange={(e) => setName(e.target.value.replace(/\s/g, '-'))} placeholder="triage-bot" autoFocus />
        </Field>
        <Field label={t('common.team')}>
          <TeamSelect value={team} onChange={(id) => (setTeam(id), setPicked([]))} allowNone={isAdmin} />
        </Field>
        <ModelPicker value={model} onChange={setChosen} />
      </div>
      <Field label={t('newAgent.instructions')}>
        <Textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder={t('newAgent.instructionsPh')} className="min-h-[64px]" />
      </Field>
      <Field group label={t('newAgent.where')}>
        <div className="flex gap-3">
          <Choice title={t('newAgent.newVm')} sub={`${shortImage(null, me.default_image)} · ${t('size.small')}`} active={source === 'new'} onClick={() => setSource('new')} />
          <Choice title={t('newAgent.existing')} sub={picked.length ? t('newAgent.selected', { n: picked.length }) : t('newAgent.available', { n: teamVms.length })} active={source === 'existing'} onClick={() => setSource('existing')} />
        </div>
      </Field>
      {source === 'existing' && (
        <div className="max-h-[180px] overflow-y-auto rounded-ui border border-line">
          {teamVms.length === 0 && <p className="px-3 py-3 text-[13px] text-fg-3">{t('newAgent.noTeamVms')}</p>}
          {teamVms.map((v) => (
            <label key={v.id} className="flex cursor-pointer items-center gap-3 border-b border-line px-3 py-2 last:border-b-0 hover:bg-raised">
              <Checkbox checked={picked.includes(v.id)} label={v.name} onChange={(c) => setPicked(c ? [...picked, v.id] : picked.filter((x) => x !== v.id))} />
              <span className="font-mono text-[13px]">{v.name}</span>
              <span className="ml-auto font-mono text-[11.5px] text-fg-3">
                {v.cpus} vCPU · {tr('status', v.status)}
              </span>
            </label>
          ))}
        </div>
      )}
      <ErrorText error={create.error} />
    </Modal>
  )
}
