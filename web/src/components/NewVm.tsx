import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, post, put, type Agent, type NodeInfo, type Vm } from '../api'
import { useOrg } from '../ctx'
import { Choice, shortImage, SIZES } from './Choice'
import { Button, ErrorText, Field, Input, Modal, Select } from './ui'
import { t } from '../i18n'

export function TeamSelect({ value, onChange, allowNone }: { value: string; onChange: (v: string) => void; allowNone: boolean }) {
  const { org } = useOrg()
  return (
    <Select value={value} onChange={(e) => onChange(e.target.value)}>
      {allowNone && <option value="">{t('team.none')}</option>}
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
      title={t('common.newVm')}
      subtitle={t('newVm.subtitle')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
            {t('newVm.create')}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-4">
        <Field label={t('common.name')}>
          <Input mono value={name} onChange={(e) => setName(e.target.value.replace(/\s/g, '-'))} placeholder="dev-01" autoFocus />
        </Field>
        <Field label={t('common.team')}>
          <TeamSelect value={team} onChange={setTeam} allowNone={isAdmin} />
        </Field>
      </div>
      <Field label={t('newVm.image')}>
        <div className="flex gap-3">
          <Choice mono title={shortImage(null, me.default_image)} sub={t('newVm.imageServer')} active={!desktop} onClick={() => setDesktop(false)} />
          <Choice mono title={shortImage(me.desktop_image, me.default_image)} sub={t('newVm.imageDesktop')} active={desktop} onClick={() => setDesktop(true)} />
        </div>
      </Field>
      <Field label={t('newVm.size')}>
        <div className="flex gap-3">
          {SIZES.map((s) => (
            <Choice key={s.id} title={t(`size.${s.id}`)} sub={`${s.cpus} vCPU · ${s.memory_mb / 1024} GB`} active={size === s.id} onClick={() => setSize(s.id)} />
          ))}
        </div>
      </Field>
      <div className="grid grid-cols-2 gap-4">
        <Field label={t('common.node')}>
          <Select value={node} onChange={(e) => setNode(e.target.value)} disabled={!me.is_superadmin}>
            <option value="">{t('newVm.autoNode')}</option>
            {nodes.data
              ?.filter((n) => n.status === 'online')
              .map((n) => (
                <option key={n.id} value={n.id}>
                  {n.name}
                </option>
              ))}
          </Select>
        </Field>
        <Field label={t('newVm.attach')}>
          <Select value={agent} onChange={(e) => setAgent(e.target.value)} disabled={!!attachTo}>
            <option value="">{t('common.none')}</option>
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
