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
        title="Overview"
        subtitle={`${org.name} · ${org.role === 'member' ? 'your teams' : 'all teams'}`}
        actions={
          <>
            <Button icon={<Plus size={16} />} onClick={() => setModal('vm')}>
              New VM
            </Button>
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal('agent')}>
              New agent
            </Button>
          </>
        }
      />
      <div className="mt-7 flex">
        <Stat value={d?.agents ?? '–'} label="Agents" />
        <Stat value={d ? `${d.vms_running}/${d.vms_total}` : '–'} label="VMs running" />
        <Stat value={d ? `${d.nodes_online}/${d.nodes_total}` : '–'} label="Nodes online" />
        <Stat value={d?.runs_today ?? '–'} label="Runs today" />
        <Stat value={d ? compact(d.tokens_today) : '–'} label="Tokens today" />
      </div>
      <div className="mt-6 grid grid-cols-[1fr_320px] gap-6">
        <Panel title="Recent runs" className="min-h-[520px]">
          {d && d.runs.length === 0 ? (
            <Empty title="No runs yet">Create an agent, give it a VM, and send it a message in Chat.</Empty>
          ) : (
            <table className="w-full table-fixed">
              <thead>
                <tr>
                  <Th className="w-[150px]">Agent</Th>
                  <Th className="w-[110px]">Trigger</Th>
                  <Th>Working on</Th>
                  <Th className="w-[90px]">Status</Th>
                  <Th className="w-[60px]">Age</Th>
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
                      <Tag>{r.kind}</Tag>
                    </Td>
                    <Td className="truncate text-fg-2">{r.title || 'Untitled'}</Td>
                    <Td className="font-mono text-[12px] text-fg-2">{r.status}</Td>
                    <Td className="font-mono text-[12px] text-fg-3">{ago(r.updated_at)}</Td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
        <div className="flex flex-col gap-6">
          <Panel title="Nodes">
            {(d?.nodes.length ?? 0) === 0 && <Empty title="No nodes">{me.is_superadmin ? 'Add a node under Admin › Nodes to run VMs.' : 'An administrator needs to add a node.'}</Empty>}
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
                    <span className="font-mono text-[12px] text-fg-3">{n.vm_count} VMs</span>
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
                          <span>Mem</span>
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
          <Panel title="Tokens · 7 days" bodyClass="px-4 pt-4 pb-3">
            <div className="flex h-[160px] items-end gap-2">
              {d?.usage.map((u) => (
                <div key={u.date} className="flex flex-1 flex-col items-center gap-2" title={`${u.date}: ${u.tokens.toLocaleString()} tokens`}>
                  <div className="w-full rounded-[3px] bg-line-strong" style={{ height: `${Math.max(2, (u.tokens / max) * 130)}px` }} />
                  <span className="font-mono text-[11px] text-fg-3">{new Date(u.date + 'T00:00').toLocaleDateString([], { weekday: 'narrow' })}</span>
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
