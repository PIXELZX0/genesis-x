import { useQuery } from '@tanstack/react-query'
import { ChevronRight, Plus } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { api, type Agent, type NodeInfo, type Overview as O } from '../api'
import { usePageTitle } from '../components/a11y'
import { ApprovalCard, usePendingApprovals } from '../components/Approval'
import { Character } from '../components/Character'
import { HomeComposer } from '../components/HomeComposer'
import { NewAgentModal } from '../components/NewAgent'
import { NewVmModal } from '../components/NewVm'
import { Page } from '../components/Page'
import { RunState } from '../components/RunState'
import { Button, Dot, Empty, Meter, PageHeader, Panel, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, compact } from '../format'
import { locale, t, tr } from '../i18n'
import { useRooms } from '../rooms'
import { RoomAvatar, roomPreview } from './ChatRooms'

type Run = O['runs'][number]

const active = (r: Run) => r.status === 'running' || r.status === 'queued'

function greeting(name: string) {
  const h = new Date().getHours()
  return t(h < 5 ? 'home.night' : h < 12 ? 'home.morning' : h < 18 ? 'home.afternoon' : 'home.evening', { name })
}

function Section({ id, title, more, children }: { id: string; title: string; more?: ReactNode; children: ReactNode }) {
  return (
    <section aria-labelledby={id}>
      <div className="mb-2.5 flex items-baseline justify-between gap-3">
        <h2 id={id} className="text-[15px] font-semibold">
          {title}
        </h2>
        {more}
      </div>
      {children}
    </section>
  )
}

const list = 'divide-y divide-line overflow-hidden rounded-card border border-line'
const row = 'flex min-h-[60px] items-center gap-3 px-3.5 py-2.5 hover:bg-surface/60 focus-visible:outline-offset-[-2px] active:bg-surface'

function RunRow({ run, agent }: { run: Run; agent?: Agent }) {
  return (
    <li>
      <Link to={`/chat/${run.session_id}`} className={row}>
        <Character character={agent?.character} color={agent?.character_color} size={34} working={run.status === 'running'} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[14px]">{run.title || t('common.untitled')}</span>
          <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[12.5px] text-fg-3">
            <RunState status={run.status} className="font-medium" />
            <span aria-hidden>·</span>
            <span className="truncate">
              {run.agent}
              {run.kind !== 'chat' && ` · ${tr('trigger', run.kind)}`}
            </span>
          </span>
        </span>
        <span className="shrink-0 font-mono text-[11.5px] text-fg-3">{ago(run.updated_at)}</span>
      </Link>
    </li>
  )
}

/** The home page: what waits for you, what is being worked on, what is done, and a place to hand out the next task. */
export default function Overview() {
  const { org, me, can } = useOrg()
  const [modal, setModal] = useState<'vm' | 'agent' | null>(null)
  usePageTitle(t('nav.overview'))
  const q = useQuery({ queryKey: ['overview', org.id], queryFn: () => api<O>(`/api/orgs/${org.id}/overview`), refetchInterval: 5000 })
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), enabled: me.is_superadmin, refetchInterval: 10000 })
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`), staleTime: 30000 }).data ?? []
  const waiting = (usePendingApprovals().data ?? []).filter((a) => a.can_decide)
  const unread = (useRooms().data ?? []).filter((r) => r.unread > 0)
  const d = q.data
  const max = Math.max(1, ...(d?.usage.map((u) => u.tokens) ?? [1]))
  const ready = agents.filter((a) => a.vms.length > 0)
  const working = d?.runs.filter(active) ?? []
  // What waits is above, with what it asks.
  const asked = new Set(waiting.map((a) => a.session.id))
  const recent = d?.runs.filter((r) => !active(r) && !asked.has(r.session_id)) ?? []
  const summary = [waiting.length && t('home.nWaiting', { n: waiting.length }), working.length && t('home.nWorking', { n: working.length }), unread.length && t('home.nUnread', { n: unread.length })].filter(Boolean).join(' · ')
  const rows = (runs: Run[]) => (
    <ul className={list}>
      {runs.map((r) => (
        <RunRow key={r.session_id} run={r} agent={agents.find((a) => a.name === r.agent)} />
      ))}
    </ul>
  )

  return (
    <div className="flex h-full flex-col">
      <Page className="!h-auto min-h-0 flex-1">
        <PageHeader
          title={<span className="whitespace-normal">{greeting(me.name)}</span>}
          subtitle={d ? summary || t('home.allQuiet') : t('app.loading')}
          actions={
            <div className="hidden gap-2 md:flex">
              {can('computers.create') && (
                <Button icon={<Plus size={16} />} onClick={() => setModal('vm')}>
                  {t('common.newVm')}
                </Button>
              )}
              {can('agents.create') && (
                <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal('agent')}>
                  {t('common.newAgent')}
                </Button>
              )}
            </div>
          }
        />
        <div className="mt-6 grid grid-cols-1 gap-8 lg:grid-cols-[minmax(0,1fr)_320px] lg:gap-6">
          <div className="flex min-w-0 flex-col gap-8">
            {waiting.length + unread.length > 0 && (
              <Section
                id="home-needs"
                title={t('home.needsYou')}
                more={
                  waiting.length > 2 && (
                    <Link to="/approvals" className="hit text-[13px] text-fg-2 hover:text-fg">
                      {t('home.seeAll', { n: waiting.length })}
                    </Link>
                  )
                }
              >
                <div className="flex flex-col gap-3">
                  <div className={cx('grid grid-cols-1 items-start gap-3', waiting.length > 1 && 'xl:grid-cols-2')}>
                    {waiting.slice(0, 2).map((a) => (
                      <ApprovalCard key={a.id} a={a} />
                    ))}
                  </div>
                  {unread.length > 0 && (
                    <ul className={list}>
                      {unread.map((r) => (
                        <li key={r.id}>
                          <Link to={`/chat/room/${r.id}`} className={row}>
                            <RoomAvatar room={r} size={34} />
                            <span className="min-w-0 flex-1">
                              <span className="block truncate text-[14px] font-medium">{r.title}</span>
                              <span className="mt-0.5 block truncate text-[12.5px] text-fg-2">{roomPreview(r, me.id)}</span>
                            </span>
                            <span className="shrink-0 rounded-full bg-ink px-1.5 font-mono text-[11px] leading-[18px] font-medium text-on-ink">
                              {r.unread}
                              <span className="sr-only"> {t('home.unreadMessages')}</span>
                            </span>
                          </Link>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              </Section>
            )}
            {working.length > 0 && (
              <Section id="home-working" title={t('home.working')}>
                {rows(working)}
              </Section>
            )}
            {d && (
              <Section id="home-recent" title={t('home.recent')}>
                {recent.length > 0 ? (
                  rows(recent)
                ) : (
                  <div className={list}>
                    <Empty title={d.runs.length ? t('home.nothingElse') : t('overview.noRuns')}>
                      {!d.runs.length && t('overview.noRunsBody')}
                      {agents.length === 0 && can('agents.create') && (
                        <Button variant="primary" className="mt-4" icon={<Plus size={16} />} onClick={() => setModal('agent')}>
                          {t('common.newAgent')}
                        </Button>
                      )}
                    </Empty>
                  </div>
                )}
              </Section>
            )}
          </div>
          <aside aria-label={t('home.workspace')} className="flex min-w-0 flex-col gap-6">
          <Panel title={t('home.workspace')} bodyClass="grid grid-cols-2 gap-px bg-line">
            {(
              [
                ['/agents', d?.agents, t('overview.agents')],
                ['/computers', d && `${d.vms_running}/${d.vms_total}`, t('overview.vmsRunning')],
                [null, d?.runs_today, t('overview.runsToday')],
                [null, d && compact(d.tokens_today), t('overview.tokensToday')],
              ] as const
            ).map(([to, value, label]) => {
              const body = (
                <>
                  <span className="font-mono text-[20px] leading-tight">{value ?? '–'}</span>
                  <span className="mt-1 flex items-center gap-1 text-[12.5px] text-fg-2">
                    {label}
                    {to && <ChevronRight size={13} aria-hidden className="text-fg-3" />}
                  </span>
                </>
              )
              const cell = 'flex flex-col bg-[#0e0e0e] px-4 py-3'
              return to ? (
                <Link key={label} to={to} className={cx(cell, 'hover:bg-surface focus-visible:outline-offset-[-2px]')}>
                  {body}
                </Link>
              ) : (
                <div key={label} className={cell}>
                  {body}
                </div>
              )
            })}
          </Panel>
          <Panel title={t('overview.nodes')} action={d && <span className="font-mono text-[11px] text-fg-3">{t('home.nodesOnline', { n: d.nodes_online, total: d.nodes_total })}</span>}>
            {(d?.nodes.length ?? 0) === 0 && <Empty title={t('overview.noNodes')}>{me.is_superadmin ? t('overview.noNodesAdmin') : t('overview.noNodesMember')}</Empty>}
            {d?.nodes.map((n) => {
              const live = nodes.data?.find((x) => x.id === n.id)
              const cpu = live && live.capacity.cpus ? live.used.cpus / live.capacity.cpus : 0
              const memv = live && live.capacity.memory_mb ? live.used.memory_mb / live.capacity.memory_mb : 0
              return (
                <div key={n.id} className="border-b border-line px-4 py-3 last:border-b-0">
                  <div className="flex items-center justify-between">
                    <span className="flex items-center gap-2 font-mono text-[13px]">
                      <Dot status={n.status} label={tr('status', n.status)} />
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
            <ul className="flex h-[120px] items-end gap-2">
              {d?.usage.map((u) => (
                <li key={u.date} className="flex flex-1 flex-col items-center gap-2" title={t('overview.tokensTitle', { date: u.date, n: u.tokens.toLocaleString(locale()) })}>
                  <div aria-hidden className="w-full rounded-[3px] bg-field" style={{ height: `${Math.max(2, (u.tokens / max) * 90)}px` }} />
                  <span aria-hidden className="font-mono text-[11px] text-fg-3">
                    {new Date(u.date + 'T00:00').toLocaleDateString(locale(), { weekday: 'narrow' })}
                  </span>
                  <span className="sr-only">{t('overview.tokensTitle', { date: u.date, n: u.tokens.toLocaleString(locale()) })}</span>
                </li>
              ))}
            </ul>
          </Panel>
          </aside>
        </div>
      </Page>
      {ready.length > 0 && <HomeComposer agents={ready} />}
      {modal === 'vm' && <NewVmModal onClose={() => setModal(null)} />}
      {modal === 'agent' && <NewAgentModal onClose={() => setModal(null)} />}
    </div>
  )
}
