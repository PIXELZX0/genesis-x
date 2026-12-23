import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, post, put, type Agent, type NodeInfo, type Vm } from '../api'
import { useOrg } from '../ctx'
import { Choice, CUSTOM_SIZE, shortImage, SIZES } from './Choice'
import { TriangleAlert } from 'lucide-react'
import { Button, ErrorText, Field, Input, Modal, Select } from './ui'
import { mem } from '../format'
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

/** An input with its unit shown inside, on the right. */
function Unit({ unit, children }: { unit: string; children: ReactNode }) {
  return (
    <div className="relative [&_input]:pr-14 [&_input::-webkit-inner-spin-button]:appearance-none [&_input::-webkit-outer-spin-button]:appearance-none [&_input]:[appearance:textfield]">
      {children}
      <span className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 font-mono text-[11.5px] text-fg-3">{unit}</span>
    </div>
  )
}

export function NewVmModal({ onClose, attachTo }: { onClose: () => void; attachTo?: string }) {
  const { org, me, can } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const [name, setName] = useState('')
  const [team, setTeam] = useState(can('computers.manage') ? '' : (org.teams[0]?.id ?? ''))
  const [desktop, setDesktop] = useState(false)
  const [kali, setKali] = useState(false)
  const [size, setSize] = useState<(typeof SIZES)[number]['id'] | 'custom'>('medium')
  const [customCpus, setCustomCpus] = useState('2')
  const [customGb, setCustomGb] = useState('4')
  const [node, setNode] = useState('')
  const [kind, setKind] = useState<'container' | 'host'>('container')
  const [agent, setAgent] = useState(attachTo ?? '')
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), enabled: me.is_superadmin })
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })

  const create = useMutation({
    mutationFn: async () => {
      const s = spec!
      const vm = await post<Vm>(`/api/orgs/${org.id}/vms`, {
        name: name.trim(),
        team_id: team || null,
        kind,
        image: kind !== 'container' ? null : kali ? (desktop ? me.kali_desktop_image : me.kali_image) : desktop ? me.desktop_image : null,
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
      if (!attachTo) nav(`/computers/${vm.id}`)
    },
  })

  const agentChoices = (agents.data ?? []).filter((a) => a.can_manage !== false && (a.team_id ?? '') === team)
  const online = (nodes.data ?? []).filter((n) => n.status === 'online')
  const host = kind === 'host'
  // A whole-node computer needs a node that can be one and runs nothing yet.
  const hostBlock = (n: NodeInfo) =>
    n.host_computer ? t('newVm.nodeTaken', { name: n.name }) : !n.features?.includes('host_computer') ? t('newVm.nodeOld', { name: n.name }) : n.vm_count > 0 ? t('newVm.nodeBusy', { name: n.name, n: n.vm_count }) : null
  const pickKind = (k: 'container' | 'host') => {
    setKind(k)
    setNode('')
  }
  const nodeName = online.find((n) => n.id === node)?.name
  // The chosen size; a custom one is null while its numbers are out of range.
  const custom = size === 'custom'
  const cpusN = Number(customCpus)
  const gbN = Number(customGb)
  const cpusOk = customCpus !== '' && Number.isInteger(cpusN) && cpusN >= CUSTOM_SIZE.minCpus && cpusN <= CUSTOM_SIZE.maxCpus
  const gbOk = customGb !== '' && gbN >= CUSTOM_SIZE.minMemoryGb && gbN <= CUSTOM_SIZE.maxMemoryGb
  const spec = custom ? (cpusOk && gbOk ? { cpus: cpusN, memory_mb: Math.round(gbN * 1024) } : null) : SIZES.find((x) => x.id === size)!

  return (
    <Modal
      title={t('common.newVm')}
      subtitle={host ? t('newVm.hostSubtitle') : t('newVm.subtitle')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || (host && !node) || (!host && !spec) || create.isPending} onClick={() => create.mutate()}>
            {t('newVm.create')}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('common.name')}>
          <Input mono value={name} onChange={(e) => setName(e.target.value.replace(/\s/g, '-'))} placeholder="dev-01" autoFocus />
        </Field>
        <Field label={t('common.team')}>
          <TeamSelect value={team} onChange={setTeam} allowNone={can('computers.manage')} />
        </Field>
      </div>
      {me.is_superadmin && (
        <Field group label={t('newVm.kind')}>
          <div className="flex gap-3">
            <Choice title={t('newVm.kindContainer')} sub={t('newVm.kindContainerSub')} active={!host} onClick={() => pickKind('container')} />
            <Choice title={t('newVm.kindHost')} sub={t('newVm.kindHostSub')} active={host} onClick={() => pickKind('host')} />
          </div>
        </Field>
      )}
      {!host && (
        <>
          <Field group label={t('newVm.os')}>
            <div className="flex gap-3">
              <Choice title={t('newVm.osDebian')} sub={t('newVm.osDebianSub')} active={!kali} onClick={() => setKali(false)} />
              <Choice title={t('newVm.osKali')} sub={t('newVm.osKaliSub')} active={kali} onClick={() => setKali(true)} />
            </div>
          </Field>
          <Field group label={t('newVm.image')}>
            <div className="flex gap-3">
              <Choice mono title={shortImage(kali ? me.kali_image : null, me.default_image)} sub={t('newVm.imageServer')} active={!desktop} onClick={() => setDesktop(false)} />
              <Choice mono title={shortImage(kali ? me.kali_desktop_image : me.desktop_image, me.default_image)} sub={t('newVm.imageDesktop')} active={desktop} onClick={() => setDesktop(true)} />
            </div>
          </Field>
          <Field group label={t('newVm.size')}>
            <div className="flex gap-3">
              {SIZES.map((s) => (
                <Choice key={s.id} title={t(`size.${s.id}`)} sub={`${s.cpus} vCPU · ${s.memory_mb / 1024} GB`} active={size === s.id} onClick={() => setSize(s.id)} />
              ))}
              <Choice title={t('size.custom')} sub={t('size.customSub')} active={custom} onClick={() => setSize('custom')} />
            </div>
          </Field>
          {custom && (
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <Field label="vCPU" hint={!cpusOk ? t('size.cpusRange', { min: CUSTOM_SIZE.minCpus, max: CUSTOM_SIZE.maxCpus }) : undefined}>
                <Unit unit={`${CUSTOM_SIZE.minCpus}–${CUSTOM_SIZE.maxCpus}`}>
                  <Input mono type="number" inputMode="numeric" min={CUSTOM_SIZE.minCpus} max={CUSTOM_SIZE.maxCpus} step={1} value={customCpus} onChange={(e) => setCustomCpus(e.target.value)} />
                </Unit>
              </Field>
              <Field label={t('size.memory')} hint={!gbOk ? t('size.memoryRange', { min: CUSTOM_SIZE.minMemoryGb, max: CUSTOM_SIZE.maxMemoryGb }) : undefined}>
                <Unit unit="GB">
                  <Input mono type="number" inputMode="decimal" min={CUSTOM_SIZE.minMemoryGb} max={CUSTOM_SIZE.maxMemoryGb} step={0.5} value={customGb} onChange={(e) => setCustomGb(e.target.value)} />
                </Unit>
              </Field>
            </div>
          )}
        </>
      )}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('common.node')}>
          <Select value={node} onChange={(e) => setNode(e.target.value)} disabled={!me.is_superadmin}>
            <option value="">{host ? t('newVm.pickNode') : t('newVm.autoNode')}</option>
            {online
              .filter((n) => host || !n.host_computer)
              .map((n) => {
                const block = host ? hostBlock(n) : null
                return (
                  <option key={n.id} value={n.id} disabled={!!block}>
                    {block ?? (host ? `${n.name} · ${n.capacity.cpus ?? '?'} vCPU · ${mem(n.capacity.memory_mb ?? 0)}` : n.name)}
                  </option>
                )
              })}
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
      {host && (
        <div className="flex gap-2 rounded-ui border border-line-strong px-3 py-2 text-[12.5px] leading-relaxed text-fg-2">
          <TriangleAlert size={14} className="mt-0.5 shrink-0" />
          <span>{t('newVm.hostNote', { node: nodeName ?? t('newVm.theNode') })}</span>
        </div>
      )}
      <ErrorText error={create.error} />
    </Modal>
  )
}
