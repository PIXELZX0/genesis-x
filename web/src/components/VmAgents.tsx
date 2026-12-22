import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { Character } from './Character'
import { api, put, type Agent, type Vm } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { Button, Checkbox, ErrorText, Modal, SearchBox, Tag, cx } from './ui'

/** Why an agent cannot be added to or taken off `vm` here, if it cannot. */
function blocked(a: Agent, vm: Vm, on: boolean): string | null {
  if (!a.can_manage) return t('vmAgents.cantManage')
  if (!on && vm.team_id && a.team_id !== vm.team_id) return t('vmAgents.otherTeam')
  if (on && a.vms.length <= 1 && a.vms[0]?.id === vm.id) return t('vmAgents.onlyComputer')
  return null
}

/** Choose the agents that use a computer. */
export function VmAgentsModal({ vm, onClose }: { vm: Vm; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const [picked, setPicked] = useState(() => new Set(vm.agents.map((a) => a.id)))
  const [q, setQ] = useState('')
  const save = useMutation({
    mutationFn: () => put(`/api/vms/${vm.id}/agents`, { agent_ids: [...picked] }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['vm', vm.id] })
      qc.invalidateQueries({ queryKey: ['vms'] })
      qc.invalidateQueries({ queryKey: ['agents'] })
      qc.invalidateQueries({ queryKey: ['agent'] })
      onClose()
    },
  })
  const had = new Set(vm.agents.map((a) => a.id))
  const changed = picked.size !== had.size || [...picked].some((id) => !had.has(id))
  const needle = q.trim().toLowerCase()
  const list = (agents.data ?? []).filter((a) => !needle || a.name.toLowerCase().includes(needle))
  // The agents on this computer first, then the others.
  list.sort((a, b) => Number(had.has(b.id)) - Number(had.has(a.id)))
  const flip = (id: string) => {
    const next = new Set(picked)
    if (next.has(id)) next.delete(id)
    else next.add(id)
    setPicked(next)
  }

  return (
    <Modal
      title={t('vmAgents.title', { name: vm.name })}
      subtitle={t('vmAgents.subtitle')}
      onClose={onClose}
      width={560}
      footer={
        <>
          <ErrorText error={save.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!changed || save.isPending} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      {(agents.data?.length ?? 0) > 6 && <SearchBox value={q} onChange={setQ} placeholder={t('vmAgents.search')} />}
      <div className="-mx-2 flex max-h-[380px] flex-col overflow-y-auto">
        {agents.error && <ErrorText error={agents.error} />}
        {agents.data && list.length === 0 && <p className="px-2 py-3 text-[13px] text-fg-3">{agents.data.length ? t('vmAgents.noMatch') : t('vmAgents.none')}</p>}
        {list.map((a) => {
          const on = picked.has(a.id)
          // What stops a change is judged from where the agent started.
          const why = blocked(a, vm, had.has(a.id))
          const def = a.vms.find((v) => v.id === vm.id)?.is_default
          return (
            <label key={a.id} className={cx('flex items-center gap-3 rounded-ui px-2 py-2.5', why ? 'opacity-50' : 'cursor-pointer hover:bg-raised')} title={why ?? undefined}>
              <span className={cx(why && 'pointer-events-none')}>
                <Checkbox checked={on} label={a.name} onChange={() => !why && flip(a.id)} />
              </span>
              <Character character={a.character} color={a.character_color} size={28} />
              <span className="min-w-0 flex-1">
                <span className="flex items-center gap-2 text-[13.5px]">
                  <span className="truncate">{a.name}</span>
                  {def && <Tag>{t('agent.default')}</Tag>}
                </span>
                <span className="block truncate font-mono text-[11.5px] text-fg-3">
                  {why ?? (a.vms.length === 1 ? t('vmAgents.computer1') : t('vmAgents.computers', { n: a.vms.length }))}
                </span>
              </span>
            </label>
          )
        })}
      </div>
    </Modal>
  )
}
