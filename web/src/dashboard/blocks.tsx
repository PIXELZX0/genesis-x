/**
 * What the dashboard is made of. Each block gets what it shows itself, so it can stand anywhere:
 * in either column, or in a theme's HTML.
 */
import { useQuery } from '@tanstack/react-query'
import { ChevronRight, Plus } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { api, type Agent, type CustomWidget, type NodeInfo, type Overview as O } from '../api'
import { ApprovalCard, usePendingApprovals } from '../components/Approval'
import { Character } from '../components/Character'
import { NewAgentModal } from '../components/NewAgent'
import { RunState } from '../components/RunState'
import { Button, Dot, Empty, Meter, Panel, cx } from '../components/ui'
import { families, HOME_FAMILIES, WidgetView } from '../components/widget/Widget'
import { useOrg } from '../ctx'
import { ago, compact } from '../format'
import { locale, t, tr } from '../i18n'
import { useLook } from '../look/look'
import { PluginFrame } from '../look/PluginFrame'
import { RoomAvatar, roomPreview } from '../pages/ChatRooms'
import { useRooms } from '../rooms'

type Run = O['runs'][number]

export const active = (r: Run) => r.status === 'running' || r.status === 'queued'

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


export function useOverview() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['overview', org.id], queryFn: () => api<O>(`/api/orgs/${org.id}/overview`), refetchInterval: 5000 }).data
}

export function useAgents() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`), staleTime: 30000 }).data ?? []
}

export const useWaiting = () => (usePendingApprovals().data ?? []).filter((a) => a.can_decide)
export const useUnread = () => (useRooms().data ?? []).filter((r) => r.unread > 0)

function useDashboardWidgets(on = true) {
  const { org } = useOrg()
  return useQuery({ queryKey: ['widgets', org.id], queryFn: () => api<CustomWidget[]>(`/api/orgs/${org.id}/widgets`), refetchInterval: 60_000, enabled: on })
}

function Runs({ runs }: { runs: Run[] }) {
  const agents = useAgents()
  return (
    <ul className={list}>
      {runs.map((r) => (
        <RunRow key={r.session_id} run={r} agent={agents.find((a) => a.name === r.agent)} />
      ))}
    </ul>
  )
}

/** Approvals and chats that wait for the person; nothing when none do. */
function Needs() {
  const { me } = useOrg()
  const waiting = useWaiting()
  const unread = useUnread()
  if (!waiting.length && !unread.length) return null
  return (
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
  )
}

function Working() {
  const working = useOverview()?.runs.filter(active) ?? []
  if (!working.length) return null
  return (
    <Section id="home-working" title={t('home.working')}>
      <Runs runs={working} />
    </Section>
  )
}

function Recent() {
  const d = useOverview()
  const agents = useAgents()
  const [making, setMaking] = useState(false)
  // What waits is in a block of its own, with what it asks.
  const asked = new Set(useWaiting().map((a) => a.session.id))
  if (!d) return null
  const recent = d.runs.filter((r) => !active(r) && !asked.has(r.session_id))
  return (
    <Section id="home-recent" title={t('home.recent')}>
      {recent.length > 0 ? (
        <Runs runs={recent} />
      ) : (
        <div className={list}>
          <Empty title={d.runs.length ? t('home.nothingElse') : t('overview.noRuns')}>
            {!d.runs.length && t('overview.noRunsBody')}
            {agents.length === 0 && (
              <Button variant="primary" className="mt-4" icon={<Plus size={16} />} onClick={() => setMaking(true)}>
                {t('common.newAgent')}
              </Button>
            )}
          </Empty>
        </div>
      )}
      {making && <NewAgentModal onClose={() => setMaking(false)} />}
    </Section>
  )
}

function Workspace() {
  const d = useOverview()
  return (
    <Panel className="@container" title={t('home.workspace')} bodyClass="grid grid-cols-2 gap-px bg-line @xl:grid-cols-4">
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
        const cell = 'flex flex-col bg-sunken px-4 py-3'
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
  )
}

function Nodes() {
  const { me } = useOrg()
  const d = useOverview()
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), enabled: me.is_superadmin, refetchInterval: 10000 })
  return (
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
  )
}

function Tokens() {
  const d = useOverview()
  const max = Math.max(1, ...(d?.usage.map((u) => u.tokens) ?? [1]))
  return (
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
  )
}

/** One of the person's widgets, in its first Home Screen size. */
function Widget({ id }: { id: string }) {
  const w = useDashboardWidgets().data?.find((w) => w.id === id)
  if (!w) return null
  const all = families(w.layout)
  return (
    <Panel title={w.name} bodyClass="flex justify-center overflow-x-auto p-4">
      <WidgetView layout={w.layout} data={w.data} family={all.find((f) => HOME_FAMILIES.includes(f)) ?? all[0]} />
    </Panel>
  )
}

function PluginBlock({ id }: { id: string }) {
  const p = useLook().pages.find((p) => p.block && `${p.plugin}/${p.name}` === id)
  if (!p) return null
  return (
    <Panel title={p.title} action={p.menu && <Link to={`/p/${id}`} aria-label={t('dashboard.open', { name: p.title })} className="hit text-fg-3 hover:text-fg"><ChevronRight size={15} aria-hidden /></Link>}>
      <PluginFrame page={p} auto />
    </Panel>
  )
}

const BUILT_IN: Record<string, () => ReactNode> = { needs: Needs, working: Working, recent: Recent, workspace: Workspace, nodes: Nodes, tokens: Tokens }

export function Block({ id }: { id: string }) {
  const B = Object.hasOwn(BUILT_IN, id) ? BUILT_IN[id] : undefined
  if (B) return <B />
  if (id.startsWith('widget:')) return <Widget id={id.slice(7)} />
  if (id.startsWith('page:')) return <PluginBlock id={id.slice(5)} />
  return null
}

export interface BlockInfo {
  id: string
  title: string
  about: string
  kind: 'builtin' | 'widget' | 'plugin'
}

/** Everything that can be on the dashboard. */
export function useBlockList(on: boolean): BlockInfo[] {
  const widgets = useDashboardWidgets(on).data ?? []
  const { pages } = useLook()
  return [
    ...Object.keys(BUILT_IN).map((id) => ({ id, title: tr('dashboard.block', id), about: tr('dashboard.about', id), kind: 'builtin' as const })),
    ...widgets.map((w) => ({ id: `widget:${w.id}`, title: w.name, about: t('widgets.setBy', { agent: w.agent?.name ?? t('widgets.agentGone') }), kind: 'widget' as const })),
    ...pages.filter((p) => p.block).map((p) => ({ id: `page:${p.plugin}/${p.name}`, title: p.title, about: p.description ?? p.plugin, kind: 'plugin' as const })),
  ]
}
