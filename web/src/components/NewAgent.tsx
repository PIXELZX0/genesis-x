import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { api, post, type Agent, type Provider, type Vm } from '../api'
import { useOrg } from '../ctx'
import { Choice, shortImage } from './Choice'
import { TeamSelect } from './NewVm'
import { Button, Checkbox, ErrorText, Field, Input, Modal, Select, Textarea } from './ui'

export function ModelSelect({ provider, value, onChange }: { provider?: Provider; value: string; onChange: (v: string) => void }) {
  const models = provider?.models ?? []
  const custom = !!value && !models.includes(value)
  return (
    <div className="flex gap-2">
      <Select value={custom ? '__custom' : value} onChange={(e) => onChange(e.target.value === '__custom' ? '' : e.target.value)} className="font-mono text-[13px]">
        {models.map((m) => (
          <option key={m} value={m}>
            {m}
          </option>
        ))}
        <option value="__custom">Other model…</option>
      </Select>
      {(custom || models.length === 0) && <Input mono value={value} onChange={(e) => onChange(e.target.value)} placeholder="model id" />}
    </div>
  )
}

export function NewAgentModal({ onClose }: { onClose: () => void }) {
  const { org, me, isAdmin } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const providers = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`) })
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => api<Vm[]>(`/api/orgs/${org.id}/vms`) })
  const [name, setName] = useState('')
  const [team, setTeam] = useState(isAdmin ? '' : (org.teams[0]?.id ?? ''))
  const [providerId, setProviderId] = useState('')
  const [model, setModel] = useState('')
  const [prompt, setPrompt] = useState('')
  const [source, setSource] = useState<'new' | 'existing'>('new')
  const [picked, setPicked] = useState<string[]>([])

  const provider = providers.data?.find((p) => p.id === (providerId || providers.data?.[0]?.id))
  const effectiveModel = model || provider?.models[0] || ''
  const teamVms = (vms.data ?? []).filter((v) => !v.team_id || v.team_id === (team || null))

  const create = useMutation({
    mutationFn: () =>
      post<Agent>(`/api/orgs/${org.id}/agents`, {
        name: name.trim(),
        team_id: team || null,
        credential_id: provider?.id,
        model: effectiveModel,
        system_prompt: prompt,
        ...(source === 'new' ? { new_vm: { name: `${name.trim()}-vm`, cpus: 1, memory_mb: 2048 } } : { vm_ids: picked }),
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
      <Modal title="New agent" onClose={onClose} footer={<Button onClick={onClose}>Close</Button>}>
        <p className="text-[14px] text-fg-2">
          Agents need a model provider first.{' '}
          {isAdmin ? (
            <Link className="text-fg underline underline-offset-4" to="/providers" onClick={onClose}>
              Add a provider
            </Link>
          ) : (
            'Ask an organization admin to add one under Providers.'
          )}
        </p>
      </Modal>
    )
  }

  const ready = name.trim() && provider && effectiveModel && (source === 'new' || picked.length > 0)
  return (
    <Modal
      title="New agent"
      subtitle="You can change everything later in Settings."
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!ready || create.isPending} onClick={() => create.mutate()}>
            Create agent
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-4">
        <Field label="Name">
          <Input mono value={name} onChange={(e) => setName(e.target.value.replace(/\s/g, '-'))} placeholder="triage-bot" autoFocus />
        </Field>
        <Field label="Team">
          <TeamSelect value={team} onChange={(t) => (setTeam(t), setPicked([]))} allowNone={isAdmin} />
        </Field>
        <Field label="Provider">
          <Select value={provider?.id ?? ''} onChange={(e) => (setProviderId(e.target.value), setModel(''))}>
            {providers.data?.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </Select>
        </Field>
        <Field label="Model">
          <ModelSelect provider={provider} value={effectiveModel} onChange={setModel} />
        </Field>
      </div>
      <Field label="Instructions">
        <Textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="What this agent is for and how it should work." className="min-h-[64px]" />
      </Field>
      <Field label="Where it runs (at least one VM)">
        <div className="flex gap-3">
          <Choice title="Create a new VM" sub={`${shortImage(null, me.default_image)} · Small`} active={source === 'new'} onClick={() => setSource('new')} />
          <Choice title="Use existing VMs" sub={picked.length ? `${picked.length} selected` : `${teamVms.length} available`} active={source === 'existing'} onClick={() => setSource('existing')} />
        </div>
      </Field>
      {source === 'existing' && (
        <div className="max-h-[180px] overflow-y-auto rounded-ui border border-line">
          {teamVms.length === 0 && <p className="px-3 py-3 text-[13px] text-fg-3">No VMs in this team yet.</p>}
          {teamVms.map((v) => (
            <label key={v.id} className="flex cursor-pointer items-center gap-3 border-b border-line px-3 py-2 last:border-b-0 hover:bg-raised">
              <Checkbox checked={picked.includes(v.id)} onChange={(c) => setPicked(c ? [...picked, v.id] : picked.filter((x) => x !== v.id))} />
              <span className="font-mono text-[13px]">{v.name}</span>
              <span className="ml-auto font-mono text-[11.5px] text-fg-3">
                {v.cpus} vCPU · {v.status}
              </span>
            </label>
          ))}
        </div>
      )}
      <ErrorText error={create.error} />
    </Modal>
  )
}
