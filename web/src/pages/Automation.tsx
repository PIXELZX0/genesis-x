import { useQuery } from '@tanstack/react-query'
import { Timer } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { api, type Automation as A } from '../api'
import { Page } from '../components/Page'
import { Empty, PageHeader, Panel, Status, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, compact, until } from '../format'
import { t, tr } from '../i18n'

export default function Automation() {
  const { org } = useOrg()
  const nav = useNavigate()
  const d = useQuery({ queryKey: ['automation', org.id], queryFn: () => api<A>(`/api/orgs/${org.id}/automation`), refetchInterval: 10000 }).data

  return (
    <Page>
      <PageHeader title={t('nav.automation')} subtitle={t('automation.subtitle')} />
      <div className="mt-6 grid grid-cols-2 gap-6">
        <Panel title={t('automation.schedules')}>
          {d?.schedules.length === 0 ? (
            <Empty icon={<Timer size={24} />} title={t('automation.noSchedules')}>{t('automation.noSchedulesBody')}</Empty>
          ) : (
            <table className="w-full table-fixed">
              <thead>
                <tr>
                  <Th>{t('col.name')}</Th>
                  <Th className="w-[110px]">{t('col.agent')}</Th>
                  <Th className="w-[120px]">{t('col.cron')}</Th>
                  <Th className="w-[90px]">{t('col.next')}</Th>
                </tr>
              </thead>
              <tbody>
                {d?.schedules.map((s) => (
                  <tr key={s.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/agents/${s.agent_id}`)}>
                    <Td className="truncate">{s.name}</Td>
                    <Td className="truncate text-fg-2">{s.agent}</Td>
                    <Td className="font-mono text-[12.5px]">{s.cron}</Td>
                    <Td className="font-mono text-[12px] text-fg-2">{s.enabled ? until(s.next_run_at) : t('automation.paused')}</Td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
        <Panel title={t('automation.webhooks')}>
          {d?.webhooks.length === 0 ? (
            <Empty title={t('automation.noWebhooks')}>{t('automation.noWebhooksBody')}</Empty>
          ) : (
            <table className="w-full table-fixed">
              <thead>
                <tr>
                  <Th>{t('col.name')}</Th>
                  <Th className="w-[110px]">{t('col.agent')}</Th>
                  <Th>{t('col.url')}</Th>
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
      <Panel title={t('automation.recent')} className="mt-6">
        {d?.runs.length === 0 ? (
          <Empty title={t('automation.noRuns')}>{t('automation.noRunsBody')}</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[140px]">{t('col.agent')}</Th>
                <Th className="w-[100px]">{t('col.trigger')}</Th>
                <Th>{t('col.task')}</Th>
                <Th className="w-[110px]">{t('col.status')}</Th>
                <Th className="w-[90px]">{t('col.tokens')}</Th>
                <Th className="w-[70px]">{t('col.age')}</Th>
              </tr>
            </thead>
            <tbody>
              {d?.runs.map((r) => (
                <tr key={r.session_id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/chat/${r.session_id}`)}>
                  <Td className="truncate font-medium">{r.agent}</Td>
                  <Td>
                    <Tag>{tr('trigger', r.kind)}</Tag>
                  </Td>
                  <Td className="truncate text-fg-2">{r.title}</Td>
                  <Td>
                    <Status status={r.status === 'running' || r.status === 'queued' ? 'active' : r.status} label={tr('status', r.status)} />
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
