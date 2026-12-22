import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Fragment, useState } from 'react'
import { Link } from 'react-router-dom'
import { api, post, type Approval } from '../api'
import { AgentCharacter } from '../components/Character'
import { isHumanRequest, requestOutcome } from '../components/HumanRequest'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, PageHeader, Panel, Tabs, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t, tr } from '../i18n'
import { toolSummary } from '../toolSummary'

export function usePendingApprovals() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['approvals', org.id, 'pending'], queryFn: () => api<Approval[]>(`/api/orgs/${org.id}/approvals`), refetchInterval: 10000 })
}

export function DecideButtons({ a }: { a: Approval }) {
  const qc = useQueryClient()
  const decide = useMutation({
    mutationFn: (approve: boolean) => post(`/api/approvals/${a.id}`, { approve }),
    onSettled: () => {
      qc.invalidateQueries({ queryKey: ['approvals'] })
      qc.invalidateQueries({ queryKey: ['session', a.session.id] })
    },
  })
  return (
    <span className="flex items-center justify-end gap-2">
      <ErrorText error={decide.error} />
      <Button size="sm" disabled={decide.isPending} onClick={() => decide.mutate(false)}>
        {t('approval.deny')}
      </Button>
      <Button size="sm" variant="primary" disabled={decide.isPending} onClick={() => decide.mutate(true)}>
        {t('approval.approve')}
      </Button>
    </span>
  )
}

export function decisionLabel(a: Approval): string {
  if (a.status === 'approved') return t('approval.approved', { by: a.decided_by ?? '—' })
  if (a.status === 'denied') return t('approval.denied', { by: a.decided_by ?? '—' })
  return t('approval.expired')
}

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
      <Panel className="mt-4">
        {rows.length === 0 ? (
          <Empty title={tab === 'pending' ? t('approvals.none') : t('approvals.noneDecided')} />
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>{t('approvals.agentSession')}</Th>
                <Th className="w-[150px]">{t('harness.tool')}</Th>
                <Th className="w-[280px]">{t('approvals.input')}</Th>
                <Th className="w-[100px]">{tab === 'pending' ? t('approvals.waiting') : t('col.time')}</Th>
                <Th className="w-[180px]">{tab === 'pending' ? '' : t('approvals.decision')}</Th>
              </tr>
            </thead>
            <tbody>
              {rows.map((a) => (
                <Fragment key={a.id}>
                  <tr className={a.tool === 'script' ? '[&>td]:border-b-0' : undefined}>
                    <Td>
                      <div className="flex items-center gap-3">
                        <AgentCharacter id={a.agent.id} size={34} />
                        <div className="min-w-0">
                          <span className="block truncate text-[14px] font-medium">{a.agent.name}</span>
                          <Link to={`/chat/${a.session.id}`} className="block truncate text-[12.5px] text-fg-3 hover:text-fg-2">
                            {[a.session.title || t('chat.new'), tr('trigger', a.session.kind), a.session.started_by].filter(Boolean).join(' · ')}
                          </Link>
                        </div>
                      </div>
                    </Td>
                    <Td className="font-mono text-[12.5px]">{isHumanRequest(a) ? tr('human.kind', a.kind ?? '') : a.tool}</Td>
                    <Td>
                      <span className="block truncate font-mono text-[12.5px] text-fg-2" title={JSON.stringify(a.input, null, 1)}>
                        {toolSummary(a.tool, a.input) || (a.tool === 'script' ? String(a.input.code ?? '') : JSON.stringify(a.input))}
                      </span>
                      <span className="block truncate font-mono text-[11px] text-fg-3" title={a.rule}>{isHumanRequest(a) ? (a.kind === 'takeover' ? a.vm?.name : a.input.reason as string) : a.rule}</span>
                    </Td>
                    <Td className={tab === 'pending' ? 'font-mono text-[12.5px] text-warn' : 'font-mono text-[12px] text-fg-3'}>{ago(tab === 'pending' ? a.created_at : a.decided_at)}</Td>
                    <Td>
                      {tab === 'pending' ? (
                        !a.can_decide ? (
                          <span className="text-[12px] text-fg-3">{t('approval.waitManager')}</span>
                        ) : isHumanRequest(a) ? (
                          // Secrets and the screen are given in the chat, where the card has the form or the screen.
                          <span className="flex justify-end">
                            <Link to={`/chat/${a.session.id}`} className="inline-flex h-7 items-center rounded-ui bg-ink px-2.5 text-[13px] font-medium text-on-ink hover:bg-white/85">
                              {tr('human.answer', a.kind ?? '')}
                            </Link>
                          </span>
                        ) : (
                          <DecideButtons a={a} />
                        )
                      ) : (
                        <Tag tone={a.status === 'approved' ? 'ok' : a.status === 'denied' ? 'err' : 'warn'}>{isHumanRequest(a) ? requestOutcome(a) : decisionLabel(a)}</Tag>
                      )}
                    </Td>
                  </tr>
                  {a.tool === 'script' && (
                    // The person approves the whole script, so all of it is there to read.
                    <tr>
                      <td colSpan={5} className="border-b border-line px-4 pb-3">
                        <details open={tab === 'pending'} className="font-mono text-[12px]">
                          <summary className="cursor-pointer text-fg-3 hover:text-fg-2">{t('script.show')}</summary>
                          <pre className="mt-1.5 max-h-[320px] overflow-auto rounded-ui border border-line p-2.5 break-words whitespace-pre-wrap text-fg-2">{String(a.input.code ?? '')}</pre>
                        </details>
                      </td>
                    </tr>
                  )}
                </Fragment>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      <p className="mt-4 text-[12.5px] text-fg-3">{t('approvals.who')}</p>
    </Page>
  )
}
