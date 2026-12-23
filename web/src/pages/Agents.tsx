import { useQuery } from '@tanstack/react-query'
import { Plus, Server } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, type Agent } from '../api'
import { Character } from '../components/Character'
import { NewAgentModal } from '../components/NewAgent'
import { Page } from '../components/Page'
import { ToolIcons } from '../components/ToolIcons'
import { Button, Empty, PageHeader, Panel, SearchBox, Segmented, Status, Tag, Td, Th, Table, RowLink } from '../components/ui'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'

export default function Agents() {
  const { org, can } = useOrg()
  const nav = useNavigate()
  const [q, setQ] = useState('')
  const [team, setTeam] = useState('all')
  const [modal, setModal] = useState(false)
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`), refetchInterval: 10000 })
  const teamName = (id: string | null) => org.teams.find((t) => t.id === id)?.name ?? (id ? t('agents.otherTeam') : '—')
  const rows = (agents.data ?? []).filter((a) => (team === 'all' || (a.team_id ?? 'none') === team) && (a.name + a.description).toLowerCase().includes(q.toLowerCase()))

  return (
    <Page>
      <PageHeader
        title={t('nav.agents')}
        subtitle={t('agents.subtitle', { org: org.name })}
        actions={
          can('agents.create') && (
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal(true)}>
              {t('common.newAgent')}
            </Button>
          )
        }
      />
      <div className="mt-6 flex flex-wrap items-center justify-between gap-3">
        <SearchBox value={q} onChange={setQ} placeholder={t('agents.search')} className="w-[260px]" />
        {org.teams.length > 0 && <Segmented value={team} onChange={setTeam} options={[{ id: 'all', label: t('common.allTeams') }, ...org.teams.map((t) => ({ id: t.id, label: t.name }))]} />}
      </div>
      <Panel className="mt-6">
        {agents.data && rows.length === 0 ? (
          <Empty icon={<Character size={64} />} title={agents.data.length ? t('agents.noMatch') : t('agents.none')}>
            {agents.data.length ? t('common.tryOtherSearch') : t('agents.noneBody')}
          </Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('col.agent')}</Th>
                <Th className="w-[180px]">{t('col.model')}</Th>
                <Th className="w-[170px]">{t('col.vms')}</Th>
                <Th className="w-[140px]">{t('col.tools')}</Th>
                <Th className="w-[120px]">{t('col.team')}</Th>
                <Th className="w-[90px]">{t('col.status')}</Th>
              </tr>
            </thead>
            <tbody>
              {rows.map((a) => (
                <tr key={a.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/agents/${a.id}`)}>
                  <Td className="h-[58px]">
                    <div className="flex items-center gap-3">
                      <Character character={a.character} color={a.character_color} size={34} working={a.status === 'running'} />
                      <div className="min-w-0">
                        <div className="truncate font-medium">
                          <RowLink to={`/agents/${a.id}`}>{a.name}</RowLink>
                        </div>
                        <div className="truncate text-[12.5px] text-fg-3">{a.description || a.provider?.name || ''}</div>
                      </div>
                    </div>
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">{a.model}</Td>
                  <Td>
                    {a.vms.length === 0 ? (
                      <Tag tone="warn">{t('agents.noVm')}</Tag>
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
                    <Status status={a.status === 'running' ? 'active' : 'idle'} label={tr('status', a.status === 'running' ? 'active' : 'idle')} />
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
      {modal && <NewAgentModal onClose={() => setModal(false)} />}
    </Page>
  )
}
