import { useQuery } from '@tanstack/react-query'
import { Plus, Server, SquareTerminal, UserPlus } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, type Vm } from '../api'
import { shortImage } from '../components/Choice'
import { NewVmModal } from '../components/NewVm'
import { VmAgentsModal } from '../components/VmAgents'
import { Page } from '../components/Page'
import { Button, Empty, PageHeader, Panel, SearchBox, Segmented, Status, Tag, Td, Th, Table, RowLink } from '../components/ui'
import { useOrg } from '../ctx'
import { mem } from '../format'
import { t } from '../i18n'

export default function Vms() {
  const { org, me, can } = useOrg()
  const nav = useNavigate()
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState('all')
  const [modal, setModal] = useState(false)
  const [assigning, setAssigning] = useState<Vm | null>(null)
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => api<Vm[]>(`/api/orgs/${org.id}/vms`), refetchInterval: 5000 })
  const rows = (vms.data ?? []).filter((v) => (filter === 'all' || v.status === filter) && v.name.toLowerCase().includes(q.toLowerCase()))

  return (
    <Page>
      <PageHeader
        title={t('nav.vms')}
        subtitle={t('vms.subtitle')}
        actions={
          can('computers.create') && (
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal(true)}>
              {t('common.newVm')}
            </Button>
          )
        }
      />
      <div className="mt-6 flex flex-wrap items-center justify-between gap-3">
        <SearchBox value={q} onChange={setQ} placeholder={t('vms.search')} className="w-[260px]" />
        <Segmented
          value={filter}
          onChange={setFilter}
          options={[
            { id: 'all', label: t('filter.all') },
            { id: 'running', label: t('filter.running') },
            { id: 'stopped', label: t('filter.stopped') },
            { id: 'error', label: t('filter.error') },
          ]}
        />
      </div>
      <Panel className="mt-6">
        {vms.data && rows.length === 0 ? (
          <Empty icon={<Server size={28} />} title={vms.data.length ? t('vms.noMatch') : t('vms.none')}>
            {vms.data.length ? t('common.tryOtherFilter') : t('vms.noneBody')}
          </Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('col.name')}</Th>
                <Th className="w-[110px]">{t('col.status')}</Th>
                <Th className="w-[130px]">{t('col.node')}</Th>
                <Th className="w-[150px]">{t('col.spec')}</Th>
                <Th className="w-[170px]">{t('col.agents')}</Th>
                <Th className="w-[120px]">{t('col.createdBy')}</Th>
                <Th className="w-[50px]" />
              </tr>
            </thead>
            <tbody>
              {rows.map((v) => (
                <tr key={v.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/computers/${v.id}`)}>
                  <Td className="h-[56px]">
                    <div className="truncate font-mono text-[13.5px]">
                      <RowLink to={`/computers/${v.id}`}>{v.name}</RowLink>
                    </div>
                    <div className="truncate font-mono text-[11.5px] text-fg-3">{v.kind === 'host' ? t('vm.kindHost') : shortImage(v.image, me.default_image)}</div>
                  </Td>
                  <Td>
                    <Status status={v.status} />
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">{v.node_name ?? '—'}</Td>
                  <Td className="font-mono text-[12.5px] whitespace-nowrap text-fg-2">
                    {v.cpus} vCPU · {mem(v.memory_mb)}
                  </Td>
                  <Td className="text-fg-2">
                    <button
                      type="button"
                      title={t('vmAgents.assign')}
                      aria-label={[v.agents.map((a) => a.name).join(', '), `${v.name}: ${t('vmAgents.assign')}`].filter(Boolean).join(' · ')}
                      onClick={(e) => (e.stopPropagation(), setAssigning(v))}
                      className="group flex max-w-full cursor-pointer items-center gap-1.5 rounded-[4px] py-1 pr-1.5 text-left hover:text-fg"
                    >
                      <span className="truncate">{v.agents[0]?.name ?? <span className="text-fg-3">—</span>}</span>
                      {v.agents.length > 1 && <span className="shrink-0 font-mono text-[12px] text-fg-3">+{v.agents.length - 1}</span>}
                      <UserPlus size={13} className="shrink-0 text-fg-3 opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100 pointer-coarse:opacity-100" />
                    </button>
                  </Td>
                  <Td className="truncate text-fg-2">{v.created_by_agent ? <Tag>{t('common.agentTag')}</Tag> : v.created_by_name}</Td>
                  <Td>
                    <button title={t('vms.openTerminal')} aria-label={`${v.name}: ${t('vms.openTerminal')}`} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={(e) => (e.stopPropagation(), nav(`/computers/${v.id}?tab=terminal`))}>
                      <SquareTerminal size={15} />
                    </button>
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
      {modal && <NewVmModal onClose={() => setModal(false)} />}
      {assigning && <VmAgentsModal vm={assigning} onClose={() => setAssigning(null)} />}
    </Page>
  )
}
