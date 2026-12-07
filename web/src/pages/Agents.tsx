import { useQuery } from '@tanstack/react-query'
import { Bot, Plus, Server } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, type Agent } from '../api'
import { NewAgentModal } from '../components/NewAgent'
import { Page } from '../components/Page'
import { ToolIcons } from '../components/ToolIcons'
import { Button, Empty, PageHeader, Panel, SearchBox, Segmented, Status, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'

export default function Agents() {
  const { org } = useOrg()
  const nav = useNavigate()
  const [q, setQ] = useState('')
  const [team, setTeam] = useState('all')
  const [modal, setModal] = useState(false)
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`), refetchInterval: 10000 })
  const teamName = (id: string | null) => org.teams.find((t) => t.id === id)?.name ?? (id ? 'Other team' : '—')
  const rows = (agents.data ?? []).filter((a) => (team === 'all' || (a.team_id ?? 'none') === team) && (a.name + a.description).toLowerCase().includes(q.toLowerCase()))

  return (
    <Page>
      <PageHeader
        title="Agents"
        subtitle={`AI agents in ${org.name}. Every agent runs its tools on its own VMs.`}
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal(true)}>
            New agent
          </Button>
        }
      />
      <div className="mt-6 flex items-center justify-between">
        <SearchBox value={q} onChange={setQ} placeholder="Search agents" className="w-[260px]" />
        {org.teams.length > 0 && <Segmented value={team} onChange={setTeam} options={[{ id: 'all', label: 'All teams' }, ...org.teams.map((t) => ({ id: t.id, label: t.name }))]} />}
      </div>
      <Panel className="mt-6">
        {agents.data && rows.length === 0 ? (
          <Empty icon={<Bot size={28} />} title={agents.data.length ? 'No agents match' : 'No agents yet'}>
            {agents.data.length ? 'Try a different search.' : 'Create an agent and give it at least one VM to work on.'}
          </Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>Agent</Th>
                <Th className="w-[180px]">Model</Th>
                <Th className="w-[170px]">VMs</Th>
                <Th className="w-[140px]">Tools</Th>
                <Th className="w-[120px]">Team</Th>
                <Th className="w-[90px]">Status</Th>
              </tr>
            </thead>
            <tbody>
              {rows.map((a) => (
                <tr key={a.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/agents/${a.id}`)}>
                  <Td className="h-[58px]">
                    <div className="truncate font-medium">{a.name}</div>
                    <div className="truncate text-[12.5px] text-fg-3">{a.description || a.provider?.name || ''}</div>
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">{a.model}</Td>
                  <Td>
                    {a.vms.length === 0 ? (
                      <Tag tone="warn">no VM</Tag>
                    ) : (
                      <span className="flex items-center gap-2 font-mono text-[12.5px] text-fg-2">
                        <Server size={14} className="text-fg-3" />
                        {a.vms[0].name}
                        {a.vms.length > 1 && <span className="text-fg-3">+{a.vms.length - 1}</span>}
                      </span>
                    )}
                  </Td>
                  <Td>
                    <ToolIcons tools={a.tools} />
                  </Td>
                  <Td className="truncate text-fg-2">{teamName(a.team_id)}</Td>
                  <Td>
                    <Status status={a.status === 'running' ? 'active' : 'idle'} label={a.status === 'running' ? 'active' : 'idle'} />
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {modal && <NewAgentModal onClose={() => setModal(false)} />}
    </Page>
  )
}
