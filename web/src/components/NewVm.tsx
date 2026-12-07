import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, post, put, type Agent, type NodeInfo, type Vm } from '../api'
import { useOrg } from '../ctx'
import { Choice, shortImage, SIZES } from './Choice'
import { Button, ErrorText, Field, Input, Modal, Select } from './ui'

export function TeamSelect({ value, onChange, allowNone }: { value: string; onChange: (v: string) => void; allowNone: boolean }) {
  const { org } = useOrg()
  return (
    <Select value={value} onChange={(e) => onChange(e.target.value)}>
      {allowNone && <option value="">None (organization-wide)</option>}
      {org.teams.map((t) => (
        <option key={t.id} value={t.id}>
          {t.name}
        </option>
      ))}
    </Select>
  )
}

export function NewVmModal({ onClose, attachTo }: { onClose: () => void; attachTo?: string }) {
  const { org, me, isAdmin } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const [name, setName] = useState('')
  const [team, setTeam] = useState(isAdmin ? '' : (org.teams[0]?.id ?? ''))
  const [desktop, setDesktop] = useState(false)
  const [size, setSize] = useState<(typeof SIZES)[number]['id']>('medium')
  const [node, setNode] = useState('')
  const [agent, setAgent] = useState(attachTo ?? '')
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), enabled: me.is_superadmin })
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })

  const create = useMutation({
    mutationFn: async () => {
      const s = SIZES.find((x) => x.id === size)!
      const vm = await post<Vm>(`/api/orgs/${org.id}/vms`, {
        name: name.trim(),
        team_id: team || null,
        image: desktop ? me.desktop_image : null,
        cpus: s.cpus,
        memory_mb: s.memory_mb,
        node_id: node || null,
      })
      const a = agents.data?.find((x) => x.id === agent)
      if (a) {
        await put(`/api/agents/${a.id}/vms`, { vm_ids: [...a.vms.map((v) => v.id), vm.id], default: a.vms.find((v) => v.is_default)?.id })
      }
      return vm
    },
    onSuccess: (vm) => {
      qc.invalidateQueries({ queryKey: ['vms'] })
      qc.invalidateQueries({ queryKey: ['agents'] })
      qc.invalidateQueries({ queryKey: ['agent'] })
      qc.invalidateQueries({ queryKey: ['overview'] })
      onClose()
      if (!attachTo) nav(`/vms/${vm.id}`)
    },
  })

  const agentChoices = (agents.data ?? []).filter((a) => a.can_manage !== false && (a.team_id ?? '') === team)

  return (
    <Modal
      title="New VM"
      subtitle="Placed on the least-loaded node that fits."
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
            Create VM
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-4">
        <Field label="Name">
          <Input mono value={name} onChange={(e) => setName(e.target.value.replace(/\s/g, '-'))} placeholder="dev-01" autoFocus />
        </Field>
        <Field label="Team">
          <TeamSelect value={team} onChange={setTeam} allowNone={isAdmin} />
        </Field>
      </div>
      <Field label="Image">
        <div className="flex gap-3">
          <Choice mono title={shortImage(null, me.default_image)} sub="shell · files · headless browser" active={!desktop} onClick={() => setDesktop(false)} />
          <Choice mono title={shortImage(me.desktop_image, me.default_image)} sub="+ desktop · VNC · computer use" active={desktop} onClick={() => setDesktop(true)} />
        </div>
      </Field>
      <Field label="Size">
        <div className="flex gap-3">
          {SIZES.map((s) => (
            <Choice key={s.id} title={s.label} sub={`${s.cpus} vCPU · ${s.memory_mb / 1024} GB`} active={size === s.id} onClick={() => setSize(s.id)} />
          ))}
        </div>
      </Field>
      <div className="grid grid-cols-2 gap-4">
        <Field label="Node">
          <Select value={node} onChange={(e) => setNode(e.target.value)} disabled={!me.is_superadmin}>
            <option value="">Auto · least loaded</option>
            {nodes.data
              ?.filter((n) => n.status === 'online')
              .map((n) => (
                <option key={n.id} value={n.id}>
                  {n.name}
                </option>
              ))}
          </Select>
        </Field>
        <Field label="Attach to agent">
          <Select value={agent} onChange={(e) => setAgent(e.target.value)} disabled={!!attachTo}>
            <option value="">None</option>
            {agentChoices.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </Select>
        </Field>
      </div>
      <ErrorText error={create.error} />
    </Modal>
  )
}
