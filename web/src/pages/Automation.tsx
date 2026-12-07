import { useQuery } from '@tanstack/react-query'
import { Timer } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { api, type Automation as A } from '../api'
import { Page } from '../components/Page'
import { Empty, PageHeader, Panel, Status, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, compact, until } from '../format'

export default function Automation() {
  const { org } = useOrg()
  const nav = useNavigate()
  const d = useQuery({ queryKey: ['automation', org.id], queryFn: () => api<A>(`/api/orgs/${org.id}/automation`), refetchInterval: 10000 }).data

  return (
    <Page>
      <PageHeader title="Automation" subtitle="Schedules, webhooks and background tasks. Add them from an agent's page." />
      <div className="mt-6 grid grid-cols-2 gap-6">
        <Panel title="Schedules">
          {d?.schedules.length === 0 ? (
            <Empty icon={<Timer size={24} />} title="No schedules">Open an agent › Schedules to run it on a cron.</Empty>
          ) : (
            <table className="w-full table-fixed">
              <thead>
                <tr>
                  <Th>Name</Th>
                  <Th className="w-[110px]">Agent</Th>
                  <Th className="w-[120px]">Cron</Th>
                  <Th className="w-[90px]">Next</Th>
                </tr>
              </thead>
              <tbody>
                {d?.schedules.map((s) => (
                  <tr key={s.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/agents/${s.agent_id}`)}>
                    <Td className="truncate">{s.name}</Td>
                    <Td className="truncate text-fg-2">{s.agent}</Td>
                    <Td className="font-mono text-[12.5px]">{s.cron}</Td>
                    <Td className="font-mono text-[12px] text-fg-2">{s.enabled ? until(s.next_run_at) : 'paused'}</Td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
        <Panel title="Webhooks">
          {d?.webhooks.length === 0 ? (
            <Empty title="No webhooks">Open an agent › Webhooks to trigger it from other systems.</Empty>
          ) : (
            <table className="w-full table-fixed">
              <thead>
                <tr>
                  <Th>Name</Th>
                  <Th className="w-[110px]">Agent</Th>
                  <Th>URL</Th>
                </tr>
              </thead>
              <tbody>
                {d?.webhooks.map((w) => (
                  <tr key={w.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/agents/${w.agent_id}`)}>
                    <Td className="truncate">{w.name}</Td>
                    <Td className="truncate text-fg-2">{w.agent}</Td>
                    <Td className="truncate font-mono text-[11.5px] text-fg-3">{w.url}</Td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
      </div>
      <Panel title="Recent background runs" className="mt-6">
        {d?.runs.length === 0 ? (
          <Empty title="No background runs yet">Tasks, schedules, webhooks and API calls show up here.</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[140px]">Agent</Th>
                <Th className="w-[100px]">Trigger</Th>
                <Th>Task</Th>
                <Th className="w-[110px]">Status</Th>
                <Th className="w-[90px]">Tokens</Th>
                <Th className="w-[70px]">Age</Th>
              </tr>
            </thead>
            <tbody>
              {d?.runs.map((r) => (
                <tr key={r.session_id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/chat/${r.session_id}`)}>
                  <Td className="truncate font-medium">{r.agent}</Td>
                  <Td>
                    <Tag>{r.kind}</Tag>
                  </Td>
                  <Td className="truncate text-fg-2">{r.title}</Td>
                  <Td>
                    <Status status={r.status === 'running' || r.status === 'queued' ? 'active' : r.status} label={r.status} />
                  </Td>
                  <Td className="font-mono text-[12px] text-fg-2">{compact(r.tokens)}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{ago(r.updated_at)}</Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </Page>
  )
}
