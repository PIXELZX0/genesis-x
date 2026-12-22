import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { api, type Approval } from '../api'
import { ApprovalCard, CallPreview, callLine, decisionLabel, usePendingApprovals } from '../components/Approval'
import { AgentCharacter } from '../components/Character'
import { isHumanRequest, requestOutcome } from '../components/HumanRequest'
import { Page } from '../components/Page'
import { answerLine } from '../components/Question'
import { Empty, PageHeader, Panel, Tabs, Tag, Td, Th, Table } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t, tr } from '../i18n'

export default function Approvals() {
  const { org } = useOrg()
  const [tab, setTab] = useState<'pending' | 'decided'>('pending')
  const pending = usePendingApprovals()
  const decided = useQuery({ queryKey: ['approvals', org.id, 'decided'], queryFn: () => api<Approval[]>(`/api/orgs/${org.id}/approvals?status=decided`), enabled: tab === 'decided' })
  const rows = (tab === 'pending' ? pending.data : decided.data) ?? []
  const n = pending.data?.length ?? 0

  return (
    <Page>
      <PageHeader title={t('approvals.title')} subtitle={t('approvals.subtitle')} />
      <div className="mt-6">
        <Tabs
          value={tab}
          onChange={setTab}
          tabs={[
            { id: 'pending', label: n ? `${t('approvals.pending')} · ${n}` : t('approvals.pending') },
            { id: 'decided', label: t('approvals.decided') },
          ]}
        />
      </div>
      {tab === 'pending' ? (
        <section aria-label={t('approvals.pending')} className="mt-4">
          {rows.length === 0 ? (
            <Panel>
              <Empty title={pending.data ? t('approvals.none') : t('app.loading')} />
            </Panel>
          ) : (
            <div className="grid grid-cols-1 items-start gap-4 lg:grid-cols-2">
              {rows.map((a) => (
                <ApprovalCard key={a.id} a={a} level={2} />
              ))}
            </div>
          )}
        </section>
      ) : (
        <Panel className="mt-4">
          {rows.length === 0 ? (
            <Empty title={decided.data ? t('approvals.noneDecided') : t('app.loading')} />
          ) : (
            <Table label={t('approvals.decided')}>
              <thead>
                <tr>
                  <Th>{t('approvals.agentSession')}</Th>
                  <Th className="w-[150px]">{t('harness.tool')}</Th>
                  <Th className="w-[320px]">{t('approvals.input')}</Th>
                  <Th className="w-[80px]">{t('col.time')}</Th>
                  <Th className="w-[180px]">{t('approvals.decision')}</Th>
                </tr>
              </thead>
              <tbody>
                {rows.map((a) => (
                  <tr key={a.id}>
                    <Td>
                      <div className="flex items-center gap-3">
                        <AgentCharacter id={a.agent.id} size={34} />
                        <div className="min-w-0">
                          <span className="block truncate text-[14px] font-medium">{a.agent.name}</span>
                          <Link to={`/chat/${a.session.id}`} className="block truncate text-[12.5px] text-fg-3 hover:text-fg-2 hover:underline">
                            {[a.session.title || t('chat.new'), tr('trigger', a.session.kind), a.session.started_by].filter(Boolean).join(' · ')}
                          </Link>
                        </div>
                      </div>
                    </Td>
                    <Td className="font-mono text-[12.5px]">{isHumanRequest(a) ? tr('human.kind', a.kind ?? '') : a.tool}</Td>
                    <Td className="py-2">
                      {isHumanRequest(a) ? (
                        <span className="text-[13px] text-fg-2">{callLine(a)}</span>
                      ) : (
                        <details className="group min-w-0">
                          <summary className="cursor-pointer truncate font-mono text-[12.5px] text-fg-2 group-open:mb-2">{callLine(a)}</summary>
                          <CallPreview tool={a.tool} input={a.input} />
                        </details>
                      )}
                      <span className="block truncate font-mono text-[11px] text-fg-3" title={a.rule}>
                        {isHumanRequest(a) ? (a.kind === 'takeover' ? a.vm?.name : a.kind === 'question' ? a.result?.answers?.map(answerLine).join(' · ') : (a.input.reason as string)) : a.rule}
                      </span>
                    </Td>
                    <Td className="font-mono text-[12px] text-fg-3">{ago(a.decided_at)}</Td>
                    <Td>
                      <Tag tone={a.status === 'approved' ? 'ok' : a.status === 'denied' ? 'err' : 'warn'}>{isHumanRequest(a) ? requestOutcome(a) : decisionLabel(a)}</Tag>
                    </Td>
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
        </Panel>
      )}
      <p className="mt-4 text-[12.5px] text-fg-3">{t('approvals.who')}</p>
    </Page>
  )
}
