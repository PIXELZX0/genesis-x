import { useQuery } from '@tanstack/react-query'
import { Plus } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, type NodeInfo, type Overview as O } from '../api'
import { NewAgentModal } from '../components/NewAgent'
import { NewVmModal } from '../components/NewVm'
import { Page, Stat } from '../components/Page'
import { Button, Dot, Empty, Meter, PageHeader, Panel, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, compact } from '../format'
import { locale, t, tr } from '../i18n'

export default function Overview() {
  const { org, me } = useOrg()
  const nav = useNavigate()
  const [modal, setModal] = useState<'vm' | 'agent' | null>(null)
  const q = useQuery({ queryKey: ['overview', org.id], queryFn: () => api<O>(`/api/orgs/${org.id}/overview`), refetchInterval: 5000 })
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), enabled: me.is_superadmin, refetchInterval: 10000 })
  const d = q.data
  const max = Math.max(1, ...(d?.usage.map((u) => u.tokens) ?? [1]))

  return (
    <Page>
      <PageHeader
        title={t('nav.overview')}
        subtitle={t(org.role === 'member' ? 'overview.yourTeams' : 'overview.allTeams', { org: org.name })}
        actions={
          <>
            <Button icon={<Plus size={16} />} onClick={() => setModal('vm')}>
              {t('common.newVm')}
            </Button>
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal('agent')}>
              {t('common.newAgent')}
            </Button>
          </>
        }
      />
      <div className="mt-7 flex">
        <Stat value={d?.agents ?? '–'} label={t('overview.agents')} />
        <Stat value={d ? `${d.vms_running}/${d.vms_total}` : '–'} label={t('overview.vmsRunning')} />
        <Stat value={d ? `${d.nodes_online}/${d.nodes_total}` : '–'} label={t('overview.nodesOnline')} />
        <Stat value={d?.runs_today ?? '–'} label={t('overview.runsToday')} />
        <Stat value={d ? compact(d.tokens_today) : '–'} label={t('overview.tokensToday')} />
      </div>
      <div className="mt-6 grid grid-cols-[1fr_320px] gap-6">
        <Panel title={t('overview.recentRuns')} className="min-h-[520px]">
          {d && d.runs.length === 0 ? (
            <Empty title={t('overview.noRuns')}>{t('overview.noRunsBody')}</Empty>
          ) : (
            <table className="w-full table-fixed">
              <thead>
                <tr>
                  <Th className="w-[150px]">{t('col.agent')}</Th>
                  <Th className="w-[110px]">{t('col.trigger')}</Th>
                  <Th>{t('col.workingOn')}</Th>
                  <Th className="w-[90px]">{t('col.status')}</Th>
                  <Th className="w-[60px]">{t('col.age')}</Th>
                </tr>
              </thead>
              <tbody>
                {d?.runs.map((r) => (
                  <tr key={r.session_id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/chat/${r.session_id}`)}>
                    <Td>
                      <span className="flex items-center gap-2 truncate font-medium">
                        <Dot status={r.status === 'running' || r.status === 'queued' ? 'active' : r.status} />
                        {r.agent}
                      </span>
                    </Td>
                    <Td>
                      <Tag>{tr('trigger', r.kind)}</Tag>
                    </Td>
                    <Td className="truncate text-fg-2">{r.title || t('common.untitled')}</Td>
                    <Td className="font-mono text-[12px] text-fg-2">{tr('status', r.status)}</Td>
                    <Td className="font-mono text-[12px] text-fg-3">{ago(r.updated_at)}</Td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
        <div className="flex flex-col gap-6">
          <Panel title={t('overview.nodes')}>
            {(d?.nodes.length ?? 0) === 0 && <Empty title={t('overview.noNodes')}>{me.is_superadmin ? t('overview.noNodesAdmin') : t('overview.noNodesMember')}</Empty>}
            {d?.nodes.map((n) => {
              const live = nodes.data?.find((x) => x.id === n.id)
              const cpu = live && live.capacity.cpus ? live.used.cpus / live.capacity.cpus : 0
              const memv = live && live.capacity.memory_mb ? live.used.memory_mb / live.capacity.memory_mb : 0
              return (
                <div key={n.id} className="border-b border-line px-4 py-3 last:border-b-0">
                  <div className="flex items-center justify-between">
                    <span className="flex items-center gap-2 font-mono text-[13px]">
                      <Dot status={n.status} />
                      {n.name}
                    </span>
                    <span className="font-mono text-[12px] text-fg-3">{t('overview.vmCount', { n: n.vm_count })}</span>
                  </div>
                  {live && (
                    <div className="mt-2 grid grid-cols-2 gap-4">
                      <div>
                        <div className="mb-1 flex justify-between font-mono text-[12px] text-fg-2">
                          <span>CPU</span>
                          <span>{Math.round(cpu * 100)}%</span>
                        </div>
                        <Meter value={cpu} />
                      </div>
                      <div>
                        <div className="mb-1 flex justify-between font-mono text-[12px] text-fg-2">
                          <span>{t('overview.mem')}</span>
                          <span>{Math.round(memv * 100)}%</span>
                        </div>
                        <Meter value={memv} />
                      </div>
                    </div>
                  )}
                </div>
              )
            })}
          </Panel>
          <Panel title={t('overview.tokens7d')} bodyClass="px-4 pt-4 pb-3">
            <div className="flex h-[160px] items-end gap-2">
              {d?.usage.map((u) => (
                <div key={u.date} className="flex flex-1 flex-col items-center gap-2" title={t('overview.tokensTitle', { date: u.date, n: u.tokens.toLocaleString(locale()) })}>
                  <div className="w-full rounded-[3px] bg-line-strong" style={{ height: `${Math.max(2, (u.tokens / max) * 130)}px` }} />
                  <span className="font-mono text-[11px] text-fg-3">{new Date(u.date + 'T00:00').toLocaleDateString(locale(), { weekday: 'narrow' })}</span>
                </div>
              ))}
            </div>
          </Panel>
        </div>
      </div>
      {modal === 'vm' && <NewVmModal onClose={() => setModal(null)} />}
      {modal === 'agent' && <NewAgentModal onClose={() => setModal(null)} />}
    </Page>
  )
}
