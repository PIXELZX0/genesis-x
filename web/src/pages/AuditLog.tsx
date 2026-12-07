import { useInfiniteQuery } from '@tanstack/react-query'
import { Bot, KeyRound, Settings2, User } from 'lucide-react'
import { useState } from 'react'
import { api, type AuditEntry } from '../api'
import { Page } from '../components/Page'
import { Button, Empty, PageHeader, Panel, SearchBox, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { dateTime } from '../format'
import { t } from '../i18n'

const actorIcon: Record<string, React.ReactNode> = { user: <User size={14} />, agent: <Bot size={14} />, key: <KeyRound size={14} />, system: <Settings2 size={14} /> }

export default function AuditLog() {
  const { org, isAdmin } = useOrg()
  const [q, setQ] = useState('')
  const log = useInfiniteQuery({
    queryKey: ['audit', org.id],
    queryFn: ({ pageParam }) => api<AuditEntry[]>(`/api/orgs/${org.id}/audit?limit=100${pageParam ? `&before=${pageParam}` : ''}`),
    initialPageParam: 0,
    getNextPageParam: (last) => (last.length === 100 ? last[last.length - 1].id : undefined),
    enabled: isAdmin,
  })
  if (!isAdmin) return <Page><Empty title={t('audit.adminsOnly')}>{t('audit.adminsOnlyBody')}</Empty></Page>
  const rows = (log.data?.pages.flat() ?? []).filter((e) => `${e.actor} ${e.action} ${e.target}`.toLowerCase().includes(q.toLowerCase()))

  return (
    <Page>
      <PageHeader title={t('nav.audit')} subtitle={t('audit.subtitle')} />
      <SearchBox value={q} onChange={setQ} placeholder={t('audit.filter')} className="mt-6 w-[340px]" />
      <Panel className="mt-6">
        {log.data && rows.length === 0 ? (
          <Empty title={t('audit.empty')} />
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[170px]">{t('col.time')}</Th>
                <Th className="w-[180px]">{t('col.actor')}</Th>
                <Th className="w-[160px]">{t('col.action')}</Th>
                <Th>{t('col.target')}</Th>
                <Th className="w-[100px]">{t('col.source')}</Th>
              </tr>
            </thead>
            <tbody>
              {rows.map((e) => (
                <tr key={e.id}>
                  <Td className="font-mono text-[12px] text-fg-3">{dateTime(e.at)}</Td>
                  <Td className="truncate">
                    <span className="flex items-center gap-2">
                      <span className="text-fg-3">{actorIcon[e.actor_type]}</span>
                      {e.actor}
                    </span>
                  </Td>
                  <Td>
                    <Tag tone={e.action.includes('delete') || e.action.includes('failed') ? 'err' : undefined}>{e.action}</Tag>
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">{e.target}</Td>
                  <Td className="text-[12.5px] text-fg-3">{e.source}</Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {log.hasNextPage && (
        <div className="mt-4 flex justify-center">
          <Button onClick={() => log.fetchNextPage()} disabled={log.isFetchingNextPage}>
            {t('audit.loadOlder')}
          </Button>
        </div>
      )}
    </Page>
  )
}
