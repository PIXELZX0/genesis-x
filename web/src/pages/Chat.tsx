import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUpRight, Brain, CornerDownRight, Send, Circle, CircleAlert, CircleCheck, LoaderCircle, MessagesSquare, Copy, Download, Forward as ForwardIcon, GitBranch, GitFork, Hand, History, Hourglass, KeyRound, Layers, Check, ChevronDown, ChevronRight, ChevronUp, FileArchive, FileCode, FileSpreadsheet, FileText, Globe, Image as ImageIcon, Info, Monitor, Paperclip, Plug, Reply, Server, SquarePen, SquareTerminal, Square, TriangleAlert, Volume2, X, Wrench, LayoutDashboard } from 'lucide-react'
import { Fragment, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'
import { flushSync } from 'react-dom'
import { Link, useLocation, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, fileSize, post, uploadAttachment, type Agent, type AgentMessageCall, type ArtifactInfo, type Block, type Approval, type ChatMessage, type Compaction, type ContextBreakdown as ContextBreakdownData, type SessionDetail, type SessionListItem, type Plan, type PlanStatus, type ScriptCall, type SteerItem, type SubagentRun, type ThreadPage, type ToolResultPart } from '../api'
import { PHONE, announce, useMedia, usePageTitle } from '../components/a11y'
import { ArtifactCard, ArtifactView } from '../components/Artifact'
import { BackToChats, BackToParent } from '../components/BackToChats'
import { FullScreen } from '../components/FullScreen'
import { AgentCharacter } from '../components/Character'
import { ContextBreakdown } from '../components/ContextBreakdown'
import { DictationStatus, MicButton, joinText, useDictation } from '../components/Dictation'
import { ForwardModal, ForwardedBlock, QuoteCard, isSessionStart, parseFraming, parseSender, showMessage, type ForwardSource } from '../components/Forward'
import { JumpToBottom } from '../components/JumpToBottom'
import { Markdown } from '../components/LazyMarkdown'
import { HumanRequest, isHumanRequest, requestOutcome } from '../components/HumanRequest'
import { MessageText, SendButton, StopButton, messageBox, roundTool, sends } from '../components/MessageBox'
import { RunState, runState } from '../components/RunState'
import { Button, Dot, Empty, ErrorText, Modal, RowMenu, SearchBox, Tag, copyText, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { AudioBar, playAudio, readAloud, stopAudio, useAudio } from '../components/Audio'
import { useSpeechConfig } from '../components/Dictation'
import { clock, compact, duration, until } from '../format'
import { toolSummary as summary } from '../toolSummary'
import { CallPreview, DecideButtons, decisionLabel } from '../components/Approval'
import { ListRow, NewChat, RoomAvatar, RoomView, roomPreview } from './ChatRooms'
import { useRooms, type Room } from '../rooms'
import { useFileLimits } from './SystemFiles'
import { locale, t, tr } from '../i18n'
import { widgetCard } from '../components/widget/ChatCard'
import { getRemote, openSocket, setChatBox, useServerPicture } from '../server'
import { Writing, useWritten } from '../writing'

export default function Chat() {
  const { sessionId, roomId } = useParams()
  const { org, me } = useOrg()
  const nav = useNavigate()
  const [params] = useSearchParams()
  // An open artifact needs the room: the list steps aside unless the screen is wide.
  const artifactOpen = !!sessionId && params.has('artifact')
  const [q, setQ] = useState('')
  const [picking, setPicking] = useState(false)
  const [folded, fold] = useFoldedChats()
  const list = useQuery({ queryKey: ['sessions-org', org.id, 'per-agent'], queryFn: () => api<SessionListItem[]>(`/api/orgs/${org.id}/sessions?per_agent=true`), refetchInterval: 5000 })
  const rooms = useRooms()
  // The open session may be an earlier one with its agent: its agent's row stays selected.
  const open = useQuery({ queryKey: ['session', sessionId], queryFn: () => api<SessionDetail>(`/api/sessions/${sessionId}`), enabled: !!sessionId })
  const openAgent = open.data?.agent.id
  const chatOpen = !!(sessionId || roomId)
  // The open chat is the page's heading; alone, the list is.
  const Title = chatOpen ? 'h2' : 'h1'
  usePageTitle(chatOpen ? undefined : t('nav.chat'))
  const ql = q.toLowerCase()
  const agents = (list.data ?? []).filter((s) => (s.agent + s.title).toLowerCase().includes(ql))
  const matches = (r: Room) => (r.title + r.members.map((m) => m.name).join(' ') + r.agents.map((a) => a.name).join(' ')).toLowerCase().includes(ql)
  const teams = (rooms.data ?? []).filter((r) => r.kind === 'team' && matches(r))
  const direct = (rooms.data ?? []).filter((r) => r.kind !== 'team' && (r.last || r.id === roomId) && matches(r))
  const nothing = list.data && rooms.data && agents.length + teams.length + direct.length === 0

  return (
    <div className="flex h-full">
      {/* On a phone the list and the open chat take turns with the whole screen. */}
      <div className={cx('flex w-full shrink-0 flex-col border-line md:w-[250px] md:border-r', chatOpen && 'max-md:hidden', artifactOpen && 'max-[1599px]:hidden')}>
        <div className="flex items-center justify-between px-4 pt-5 pb-3 md:pt-6">
          <Title className="text-[24px] font-semibold tracking-tight md:text-[17px] md:tracking-normal">{t('nav.chat')}</Title>
          <button type="button" title={t('rooms.newTitle')} aria-label={t('rooms.newTitle')} className="hit cursor-pointer text-fg-2 hover:text-fg" onClick={() => setPicking(true)}>
            <SquarePen size={18} aria-hidden />
          </button>
        </div>
        <SearchBox value={q} onChange={setQ} placeholder={t('common.search')} className="mx-4 mb-3 max-md:!w-auto" />
        <div className="flex-1 overflow-y-auto border-t border-line">
          {nothing && <p className="px-4 py-6 text-[13px] text-fg-3">{q ? t('common.tryOtherSearch') : t('chat.none')}</p>}
          {agents.length > 0 && <Section label={t('rooms.agents')} count={agents.length} open={!folded.includes('agents')} onToggle={() => fold('agents')} />}
          {(!q && folded.includes('agents') ? agents.filter((s) => !!sessionId && (s.id === sessionId || s.agent_id === openAgent)) : agents).map((s) => (
            <ListRow
              key={s.id}
              active={!!sessionId && (s.id === sessionId || s.agent_id === openAgent)}
              onClick={() => nav(`/chat/${s.id}`, { state: { latest: true } })}
              avatar={<AgentCharacter id={s.agent_id} working={s.status === 'running'} />}
              title={s.agent}
              time={clock(s.updated_at)}
              state={['running', 'queued', 'waiting', 'error', 'failed'].includes(s.status) && <RunState status={s.status} className="shrink-0 font-medium" />}
              sub={s.title || t('chat.new')}
            />
          ))}
          {teams.length > 0 && <Section label={t('rooms.teams')} count={teams.length} open={!folded.includes('teams')} onToggle={() => fold('teams')} />}
          {(!q && folded.includes('teams') ? teams.filter((r) => r.id === roomId) : teams).map((r) => (
            <ListRow key={r.id} active={r.id === roomId} onClick={() => nav(`/chat/room/${r.id}`)} avatar={<RoomAvatar room={r} />} title={r.title} time={r.last ? clock(r.last.created_at) : ''} sub={roomPreview(r, me.id)} unread={r.id === roomId ? 0 : r.unread} />
          ))}
          {direct.length > 0 && <Section label={t('rooms.direct')} count={direct.length} open={!folded.includes('direct')} onToggle={() => fold('direct')} />}
          {(!q && folded.includes('direct') ? direct.filter((r) => r.id === roomId) : direct).map((r) => (
            <ListRow key={r.id} active={r.id === roomId} onClick={() => nav(`/chat/room/${r.id}`)} avatar={<RoomAvatar room={r} />} title={r.title} time={r.last ? clock(r.last.created_at) : ''} sub={roomPreview(r, me.id)} unread={r.id === roomId ? 0 : r.unread} />
          ))}
        </div>
      </div>
      {roomId ? (
        <RoomView key={roomId} id={roomId} />
      ) : sessionId ? (
        <Conversation key={sessionId} id={sessionId} />
      ) : (
        <div className="hidden flex-1 items-center justify-center md:flex">
          <Empty title={t('chat.pick')}>
            <Button className="mt-3" variant="primary" onClick={() => setPicking(true)}>
              {t('rooms.newTitle')}
            </Button>
          </Empty>
        </div>
      )}
      {picking && <NewChat onClose={() => setPicking(false)} />}
    </div>
  )
}

/** A category of the chat list; it folds away, except the chat that is open. */
function Section({ label, count, open, onToggle }: { label: string; count: number; open: boolean; onToggle: () => void }) {
  return (
    <button type="button" onClick={onToggle} aria-expanded={open} className="group flex w-full cursor-pointer items-center gap-1.5 border-b border-line px-4 pt-3 pb-1.5 text-left focus-visible:outline-offset-[-2px] pointer-coarse:min-h-11">
      <span className="label-caps !text-[10.5px] group-hover:!text-fg-2">{label}</span>
      {!open && <span className="font-mono text-[10.5px] text-fg-3">{count}</span>}
      <span className="ml-auto text-fg-3 group-hover:text-fg-2">{open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}</span>
    </button>
  )
}

/** Chat list categories folded away, kept in this browser. */
function useFoldedChats() {
  const key = 'gx.chat.folded'
  const [folded, setFolded] = useState<string[]>(() => {
    try {
      const v = JSON.parse(localStorage.getItem(key) ?? '[]')
      return Array.isArray(v) ? v : []
    } catch {
      return []
    }
  })
  const fold = (id: string) =>
    setFolded((f) => {
      const next = f.includes(id) ? f.filter((x) => x !== id) : [...f, id]
      localStorage.setItem(key, JSON.stringify(next))
      return next
    })
  return [folded, fold] as const
}

interface LiveTool {
  name: string
  input?: Record<string, unknown>
  vm?: string | null
  result?: { text: string; images: { media_type: string; data: string }[]; files?: SentPart[]; is_error: boolean; duration_ms: number }
}

/** A message picked to reply to or forward: its id, who wrote it, and what it says. */
export interface Quoted {
  id: number
  who: string
  text: string
}

/** The sessions of the caller's conversation with an agent, a page of 10 at a time from the latest back. */
function useThread(agentId: string | undefined, enabled: boolean) {
  return useInfiniteQuery({
    queryKey: ['thread', agentId],
    queryFn: ({ pageParam }) => api<ThreadPage>(`/api/agents/${agentId}/thread?limit=10${pageParam ? `&before=${pageParam}` : ''}`),
    initialPageParam: '',
    getNextPageParam: (last) => (last.has_more ? last.sessions[0]?.id : undefined),
    enabled: enabled && !!agentId,
  })
}

/** Where one session of the conversation begins: nothing for the first, a fork's origin, or the /new that started it. */
function SessionStart({ first, forked, at }: { first: boolean; forked: SessionDetail['forked_from'] | undefined; at: string }) {
  if (forked) return <ForkBanner from={forked} at={at} />
  if (first) return null
  return (
    <div className="flex justify-end">
      <div className="max-w-[80%] rounded-[8px] bg-ink px-4 py-2.5 text-[14px] leading-relaxed text-on-ink">/new</div>
    </div>
  )
}

function byScript(calls: ScriptCall[] = []): Record<string, ScriptCall[]> {
  const m: Record<string, ScriptCall[]> = {}
  for (const c of calls) (m[c.parent] ??= []).push(c)
  return m
}

/** Messages a fork copied from its origin: shown where they were first said, not again. */
const ownMessages = (d: SessionDetail, threaded: boolean) => (threaded && d.forked_from?.copied_through ? d.messages.filter((m) => m.id > d.forked_from!.copied_through!) : d.messages)

/** An earlier session of the conversation, as it ended (or as it goes, while it still runs). */
function EarlierSession({ id, first, agentName, onReply, onForward, openArtifact, onArtifact }: { id: string; first: boolean; agentName: string; onReply: (q: Quoted) => void; onForward: (f: { source: ForwardSource } & Omit<Quoted, 'id'>) => void; openArtifact: string | null; onArtifact: Ctx['onArtifact'] }) {
  const s = useQuery({
    queryKey: ['session', id],
    queryFn: () => api<SessionDetail>(`/api/sessions/${id}`),
    refetchInterval: (q) => (['running', 'queued', 'waiting'].includes(q.state.data?.status ?? '') ? 3000 : false),
  })
  const d = s.data
  const arts = useQuery({ queryKey: ['session-artifacts', id], queryFn: () => api<ArtifactInfo[]>(`/api/sessions/${id}/artifacts`) })
  const ctx = useMemo((): Ctx => {
    const results: Ctx['results'] = {}
    for (const msg of d?.messages ?? []) for (const b of msg.content) if (b.type === 'tool_result') results[b.tool_use_id] = b
    return {
      results,
      live: {},
      approvals: Object.fromEntries((d?.approvals ?? []).map((a) => [a.tool_call_id, a])),
      children: Object.fromEntries((d?.children ?? []).map((c) => [c.tool_call_id ?? c.id, c])),
      messaged: Object.fromEntries((d?.agent_messages ?? []).map((m) => [m.tool_call_id, m])),
      durations: Object.fromEntries((d?.tool_calls ?? []).map((c) => [c.id, c.duration_ms ?? 0])),
      scripted: byScript(d?.script_calls),
      artifacts: Object.fromEntries((arts.data ?? []).map((a) => [a.slug, a])),
      openArtifact,
      onArtifact,
    }
  }, [d, arts.data, openArtifact, onArtifact])
  const messages = useMemo(() => (d ? ownMessages(d, true) : []), [d])
  if (!d) return <div id={`session-${id}`} className="h-10" />
  const busy = d.status === 'running' || d.status === 'queued'
  return (
    <div id={`session-${id}`} className="flex flex-col gap-4">
      <SessionStart first={first} forked={d.forked_from} at={d.created_at} />
      <Transcript sessionId={id} messages={messages} compactions={d.compactions ?? []} busy={busy} actions ctx={ctx} agentName={agentName} onReply={onReply} onForward={onForward} working={busy && <p className="animate-pulse font-mono text-[12px] text-fg-3">{t('chat.working')}</p>} />
    </div>
  )
}

function Conversation({ id }: { id: string }) {
  const qc = useQueryClient()
  const s = useQuery({ queryKey: ['session', id], queryFn: () => api<SessionDetail>(`/api/sessions/${id}`) })
  const [messages, setMessages] = useState<ChatMessage[]>([])
  const [status, setStatus] = useState('idle')
  const [writing] = useState(() => new Writing())
  const [live, setLive] = useState<Record<string, LiveTool>>({})
  const [scriptCalls, setScriptCalls] = useState<ScriptCall[]>([])
  const scripted = useMemo(() => byScript(scriptCalls), [scriptCalls])
  const [error, setError] = useState<string | null>(null)
  const [compactions, setCompactions] = useState<Compaction[]>([])
  const [compacting, setCompacting] = useState(false)
  const [context, setContext] = useState<ContextBreakdownData | null>(null)
  const [fallback, setFallback] = useState<string | null>(null)
  // The provider whose limit the run waits at.
  const [waitingAt, setWaitingAt] = useState<string | null>(null)
  const [inbox, setInbox] = useState<SteerItem[]>([])
  useEffect(() => setInbox(s.data?.inbox ?? []), [s.data])
  const [plan, setPlan] = useState<Plan | null>(null)
  useEffect(() => setPlan(s.data?.plan ?? null), [s.data])
  const approvals = useMemo(() => Object.fromEntries((s.data?.approvals ?? []).map((a) => [a.tool_call_id, a])), [s.data])
  const children = useMemo(() => Object.fromEntries((s.data?.children ?? []).map((c) => [c.tool_call_id ?? c.id, c])), [s.data])
  const messaged = useMemo(() => Object.fromEntries((s.data?.agent_messages ?? []).map((m) => [m.tool_call_id, m])), [s.data])
  const scroller = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  // The artifact open beside the chat, in the URL so a link opens it too.
  const [params, setParams] = useSearchParams()
  const openArtifact = params.get('artifact')
  const openVersion = Number(params.get('v')) || null
  const arts = useQuery({ queryKey: ['session-artifacts', id], queryFn: () => api<ArtifactInfo[]>(`/api/sessions/${id}/artifacts`) })
  const artifacts = useMemo(() => Object.fromEntries((arts.data ?? []).map((a) => [a.slug, a])), [arts.data])
  const showArtifact = (aid: string | null, v?: number | null) =>
    setParams(
      (p) => {
        const n = new URLSearchParams(p)
        n.delete('v')
        if (aid) n.set('artifact', aid)
        else n.delete('artifact')
        if (aid && v) n.set('v', String(v))
        return n
      },
      { replace: true },
    )
  const show = useRef(showArtifact)
  show.current = showArtifact
  const onArtifact = useCallback<Ctx['onArtifact']>((aid, v) => {
    const remote = getRemote()
    // Its document only shows in the panel.
    if (remote && aid) remote.open(`/artifacts/${aid}`)
    else show.current(aid, v)
  }, [])

  useEffect(() => {
    if (!s.data) return
    setMessages(s.data.messages)
    setCompactions(s.data.compactions ?? [])
    setScriptCalls(s.data.script_calls ?? [])
    setContext(s.data.context ?? null)
    setStatus(s.data.status)
    setError(s.data.error)
    setLive((prev) => {
      const next = { ...prev }
      for (const t of s.data.tool_calls) next[t.id] = { ...(next[t.id] ?? { name: '' }), vm: t.vm ?? next[t.id]?.vm }
      return next
    })
  }, [s.data])

  useEffect(() => {
    let ws: WebSocket | null = null
    let closed = false
    let retry: ReturnType<typeof setTimeout>
    const connect = () => {
      ws = openSocket(`/api/sessions/${id}/events`)
      ws.onmessage = (e) => {
        const ev = JSON.parse(e.data)
        // Anything the run does after waiting at a provider's limit means it got room.
        if (!['steer', 'approval', 'approval_decided'].includes(ev.type)) setWaitingAt(ev.type === 'model_wait' ? ev.provider : null)
        switch (ev.type) {
          case 'status':
            setStatus(ev.status)
            if (ev.status === 'running' || ev.status === 'queued') setError(null)
            break
          case 'text_delta':
            writing.add({ text: ev.text })
            break
          case 'thinking_delta':
            writing.add({ thinking: ev.text })
            break
          case 'message':
            setMessages((m) => (m.some((x) => x.id === ev.message.id) ? m : [...m, ev.message]))
            if (ev.message.role === 'assistant') writing.clear()
            break
          case 'tool_start':
            setLive((l) => ({ ...l, [ev.id]: { ...(l[ev.id] ?? {}), name: ev.name } }))
            break
          case 'tool_call':
            setLive((l) => ({ ...l, [ev.id]: { ...(l[ev.id] ?? {}), name: ev.name, input: ev.input, vm: ev.vm } }))
            break
          case 'tool_result':
            setLive((l) => ({ ...l, [ev.id]: { ...(l[ev.id] ?? { name: '' }), result: { text: ev.text, images: ev.images, files: ev.files, is_error: ev.is_error, duration_ms: ev.duration_ms } } }))
            break
          case 'script_call':
            setScriptCalls((c) => [...c.filter((x) => x.id !== ev.id), { parent: ev.parent, id: ev.id, name: ev.name, about: ev.about }])
            break
          case 'script_result':
            setScriptCalls((c) => c.map((x) => (x.id === ev.id ? { ...x, is_error: ev.is_error, duration_ms: ev.duration_ms } : x)))
            break
          case 'plan':
            setPlan(ev.plan)
            break
          case 'artifact':
            // The agent made or changed one: open it at its latest version.
            qc.invalidateQueries({ queryKey: ['session-artifacts', id] })
            qc.invalidateQueries({ queryKey: ['artifact', ev.artifact.id] })
            qc.invalidateQueries({ queryKey: ['artifacts'] })
            // Only where there is room beside the chat: it would cover all of a phone's screen.
            if (!getRemote() && matchMedia(BESIDE).matches) show.current(ev.artifact.id)
            break
          case 'steer':
            setInbox((q) => (q.some((x) => x.id === ev.item.id) ? q : [...q, ev.item]))
            break
          case 'steer_delivered':
            setInbox((q) => q.filter((x) => !ev.ids.includes(x.id)))
            break
          case 'delegate':
          case 'agent_message':
          case 'approval':
          case 'approval_decided':
            qc.invalidateQueries({ queryKey: ['session', id] })
            qc.invalidateQueries({ queryKey: ['approvals'] })
            break
          case 'retry':
            // The streamed turn failed: drop what it showed before it is tried again.
            writing.clear()
            setLive((l) => Object.fromEntries(Object.entries(l).filter(([, v]) => v.input || v.result)))
            break
          case 'model_fallback':
            setFallback(ev.to)
            break
          case 'compacting':
            setCompacting(true)
            break
          case 'context':
            setContext(ev.context)
            break
          case 'compaction':
            setCompacting(false)
            setCompactions((c) => (c.some((x) => x.id === ev.compaction.id) ? c : [...c, ev.compaction]))
            break
          case 'error':
            setError(ev.message)
            break
          case 'done':
          case 'resync':
            writing.clear()
            setCompacting(false)
            setFallback(null)
            qc.invalidateQueries({ queryKey: ['session', id] })
            qc.invalidateQueries({ queryKey: ['sessions-org'] })
            break
        }
      }
      ws.onclose = () => {
        if (!closed) retry = setTimeout(connect, 2000)
      }
    }
    connect()
    return () => {
      closed = true
      clearTimeout(retry)
      ws?.close()
    }
  }, [id, qc, writing])

  // Stay at the end while it is followed. At once with what makes the conversation longer: a
  // scroll event that came between the two would look like the person had left the end.
  const follow = useCallback(() => {
    const el = scroller.current
    if (el && stick.current) el.scrollTop = el.scrollHeight
  }, [])
  useLayoutEffect(follow, [follow, messages, live])

  const results = useMemo(() => {
    const m: Record<string, Extract<Block, { type: 'tool_result' }>> = {}
    for (const msg of messages) for (const b of msg.content) if (b.type === 'tool_result') m[b.tool_use_id] = b
    return m
  }, [messages])

  const durations = useMemo(() => Object.fromEntries((s.data?.tool_calls ?? []).map((c) => [c.id, c.duration_ms ?? 0])), [s.data])
  const busy = status === 'running' || status === 'queued'
  const cancel = useMutation({ mutationFn: () => post(`/api/sessions/${id}/cancel`) })
  const d = s.data
  const model = d?.agent.model_rule ?? d?.agent.model
  const nav = useNavigate()
  const loc = useLocation()
  const [reply, setReply] = useState<Quoted | null>(null)
  const [starter, setStarter] = useState<{ text: string } | null>(null)
  const [forwarding, setForwarding] = useState<({ source: ForwardSource } & Omit<Quoted, 'id'>) | null>(null)
  // A chat of yours reads as one conversation with the agent, written to in its latest session.
  const threaded = !!d && d.mine && d.kind === 'chat' && !d.parent
  const thread = useThread(d?.agent.id, threaded)
  const sessions = useMemo(() => [...(thread.data?.pages ?? [])].reverse().flatMap((p) => p.sessions), [thread.data])
  const latest = thread.data?.pages[0]?.sessions.at(-1)?.id
  const earlier = threaded ? sessions.filter((x) => x.id !== id) : []
  const anchor = (loc.state as { anchor?: string } | null)?.anchor
  // Opened from the chat list: the conversation, at its end, whichever session the row had.
  const toEnd = !!(loc.state as { latest?: boolean } | null)?.latest
  useEffect(() => {
    // An earlier session opens where it is in the conversation.
    if (threaded && latest && latest !== id && !thread.isFetching) nav(`/chat/${latest}`, { replace: true, state: toEnd ? null : { anchor: id } })
  }, [threaded, latest, id, thread.isFetching, nav, toEnd])
  // The anchor is scrolled to once. It stays in the history entry, and the thread
  // refetches (on focus, after /new), so scrolling on every change pulled the
  // conversation back up to it while it went on below.
  const anchored = useRef<string | null>(null)
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = thread
  useEffect(() => {
    if (!anchor || !thread.data || anchor === id || anchored.current === anchor) return
    if (sessions.some((x) => x.id === anchor)) {
      const tm = setTimeout(() => {
        anchored.current = anchor
        stick.current = false
        document.getElementById(`session-${anchor}`)?.scrollIntoView({ block: 'start' })
      }, 400)
      return () => clearTimeout(tm)
    }
    if (hasNextPage && !isFetchingNextPage) fetchNextPage()
    // Not in this conversation: follow the latest instead of loading every page.
    else if (!hasNextPage) anchored.current = anchor
  }, [anchor, id, sessions, thread.data, hasNextPage, isFetchingNextPage, fetchNextPage])
  const inner = useRef<HTMLDivElement>(null)
  useEffect(() => {
    // Earlier sessions load above, and pictures get their size.
    const el = inner.current
    if (!el) return
    const ro = new ResizeObserver(follow)
    ro.observe(el)
    return () => ro.disconnect()
  }, [follow])
  const shown = useMemo(() => (d ? ownMessages({ ...d, messages }, threaded) : messages), [d, messages, threaded])
  const ctx = useMemo((): Ctx => ({ results, live, approvals, children, messaged, durations, scripted, artifacts, openArtifact, onArtifact }), [results, live, approvals, children, messaged, durations, scripted, artifacts, openArtifact, onArtifact])
  // Sessions nobody writes in from here: a subagent's, a channel's, a chat room's, or one with another agent.
  const elsewhere = !!(d?.parent || d?.channel || d?.room || d?.peer)
  const vmCalls = Object.values(live).map((t) => t.vm).filter(Boolean) as string[]
  const usedVms = [...new Set(vmCalls)]

  usePageTitle(d?.agent.name)
  const [details, setDetails] = useState(false)
  // What the run is doing is said when it changes, not on every word it writes.
  const said = useRef<string | null>(null)
  useEffect(() => {
    if (!d) return
    if (said.current !== null && said.current !== status && !(busy && said.current === 'queued')) announce(`${d.agent.name}: ${runState(status)}`)
    said.current = status
  }, [d, status, busy])

  if (s.error)
    return (
      <div className="min-w-0 flex-1 p-4 md:p-8">
        <BackToChats />
        <ErrorText error={s.error} />
      </div>
    )
  const runDetails = <RunContext detail={d} context={context} status={status} usedVms={usedVms} toolCount={Object.keys(live).length} plan={plan} subagents={children} />

  return (
    <>
      <div className="flex min-w-0 flex-1 flex-col border-line md:border-r">
        <div className="flex h-[60px] shrink-0 items-center gap-1 border-b border-line px-2 md:gap-3 md:px-6">
          {d?.parent ? <BackToParent parent={d.parent} /> : <BackToChats />}
          <div className="flex min-w-0 flex-1 items-center gap-3">
            {d && <AgentCharacter id={d.agent.id} size={34} working={busy} />}
            <div className="min-w-0">
              <h1 className="truncate text-[15px] font-semibold">{d?.agent.name}</h1>
              <div className="flex min-w-0 items-center gap-1.5 text-[12px] text-fg-3">
                <RunState status={status} className="font-medium" />
                {(d?.title || model) && <span aria-hidden>·</span>}
                <span className="truncate">
                  <span className="hidden md:inline">
                    {model}
                    {d?.title ? ' · ' : ''}
                  </span>
                  {d?.title}
                </span>
              </div>
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-1 md:gap-2">
            <button type="button" title={t('chat.runContext')} aria-label={t('chat.runContext')} className={cx(roundTool, !openArtifact && 'xl:hidden')} onClick={() => setDetails(true)}>
              <Info size={18} aria-hidden />
            </button>
            {/* Chats you can write in stop from the message box; these have none. */}
            {busy && elsewhere && (
              <Button icon={<Square size={14} />} onClick={() => cancel.mutate()} disabled={cancel.isPending}>
                {t('vm.stop')}
              </Button>
            )}
          </div>
        </div>
        <div
          ref={scroller}
          onScroll={(e) => {
            const el = e.currentTarget
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80
          }}
          role="log"
          aria-live="off"
          aria-label={t('chat.conversation', { name: d?.agent.name ?? '' })}
          tabIndex={0}
          className="flex-1 overflow-y-auto overscroll-contain px-4 py-5 focus-visible:outline-offset-[-2px] md:px-6 md:py-6"
        >
          <div ref={inner} className="mx-auto flex max-w-[760px] flex-col gap-4">
            {thread.hasNextPage && (
              <button className="cursor-pointer self-center font-mono text-[12px] text-fg-3 hover:text-fg disabled:opacity-50" disabled={thread.isFetchingNextPage} onClick={() => ((stick.current = false), thread.fetchNextPage())}>
                {t('rooms.older')}
              </button>
            )}
            {earlier.map((x, i) => (
              <EarlierSession key={x.id} id={x.id} first={i === 0 && !thread.hasNextPage} agentName={d?.agent.name ?? ''} onReply={setReply} onForward={setForwarding} openArtifact={openArtifact} onArtifact={onArtifact} />
            ))}
            {threaded && d && (earlier.length > 0 || d.forked_from) && <SessionStart first={earlier.length === 0} forked={d.forked_from} at={d.created_at} />}
            {d?.parent && (
              <Link to={`/chat/${d.parent.id}`} className="flex items-center gap-2 rounded-ui border border-line px-3 py-2 text-[12.5px] text-fg-2 hover:text-fg">
                <GitFork size={13} className="text-fg-3" />
                {t('chat.subagentOf', { agent: d.parent.agent, title: d.parent.title || t('chat.new') })}
                {d.parent.limits && <span className="ml-auto font-mono text-[11px] text-fg-3">{d.parent.limits.tools.join(' · ')} · {d.parent.limits.max_turns < 0 ? t('chat.unlimitedTurns') : t('chat.maxTurns', { n: d.parent.limits.max_turns })}</span>}
              </Link>
            )}
            {d?.room && (
              <Link to={`/chat/room/${d.room.id}`} className="flex items-center gap-2 rounded-ui border border-line px-3 py-2 text-[12.5px] text-fg-2 hover:text-fg">
                <MessagesSquare size={13} className="text-fg-3" />
                {t('chat.roomSession', { agent: d.agent.name, room: d.room.name || t('rooms.empty') })}
                <ArrowUpRight size={13} className="ml-auto text-fg-3" />
              </Link>
            )}
            {d?.peer && (
              <Link to={`/agents/${d.peer.id}`} className="flex items-center gap-2 rounded-ui border border-line px-3 py-2 text-[12.5px] text-fg-2 hover:text-fg">
                <AgentCharacter id={d.peer.id} size={18} />
                {t('chat.peerSession', { peer: d.peer.name, agent: d.agent.name })}
              </Link>
            )}
            {d?.forked_from && !threaded && <ForkBanner from={d.forked_from} at={d.created_at} />}
            {shown.length === 0 && d && earlier.length === 0 && !thread.hasNextPage && (
              <div className="flex flex-col items-center gap-4 py-10">
                <AgentCharacter id={d.agent.id} size={112} />
                <p className="text-center text-[14px] text-fg-2">{t('chat.sendToStart', { name: d.agent.name })}</p>
                {!elsewhere && (
                  <div className="flex flex-wrap justify-center gap-2">
                    {(['chat.starter.1', 'chat.starter.2', 'chat.starter.3'] as const).map((k) => (
                      <button key={k} type="button" onClick={() => setStarter({ text: t(k) })} className="cursor-pointer rounded-full border border-line-strong px-4 py-2 text-[13.5px] text-fg-2 hover:bg-surface hover:text-fg pointer-coarse:min-h-11">
                        {t(k)}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
            <Transcript
              sessionId={id}
              messages={shown}
              agentName={d?.agent.name ?? ''}
              onReply={setReply}
              onForward={setForwarding}
              compactions={compactions}
              writing={writing}
              onWriting={follow}
              scroller={scroller}
              busy={busy}
              actions={!elsewhere || !!d?.channel}
              ctx={ctx}
              working={busy && <p className="animate-pulse font-mono text-[12px] text-fg-3">{compacting ? t('chat.compacting') : waitingAt ? t('chat.waitingAtLimit', { provider: waitingAt }) : status === 'queued' ? t('chat.queued') : t('chat.working')}</p>}
            />
            {inbox.map((q) => (
              <Queued key={q.id} item={q} sessionId={id} />
            ))}
            {status === 'waiting' && <p className="font-mono text-[12px] text-warn">{(d?.approvals ?? []).some((a) => a.status === 'pending' && isHumanRequest(a)) ? t('chat.waitingPerson') : t('chat.waiting')}</p>}
            {fallback && busy && <p className="font-mono text-[12px] text-warn">{t('chat.fallback', { model: fallback })}</p>}
            {error && !busy && <ErrorText error={error} />}
          </div>
        </div>
        <JumpToBottom scroller={scroller} onJump={() => (stick.current = true)} />
        {d?.parent ? (
          <p className="border-t border-line px-6 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] text-center text-[12.5px] text-fg-3">{t('chat.subagentNoReply')}</p>
        ) : d?.room ? (
          <p className="border-t border-line px-6 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] text-center text-[12.5px] text-fg-3">{t('chat.roomNoReply', { agent: d.agent.name })}</p>
        ) : d?.peer ? (
          <p className="border-t border-line px-6 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] text-center text-[12.5px] text-fg-3">{t('chat.peerNoReply', { peer: d.peer.name })}</p>
        ) : d?.channel ? (
          <p className="border-t border-line px-6 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] text-center text-[12.5px] text-fg-3">{t('chat.channelNoReply', { kind: d.channel.service ?? (d.channel.kind === 'slack' ? 'Slack' : 'Telegram'), name: d.channel.name })}</p>
        ) : (
          <Composer
            sessionId={id}
            agentId={d?.agent.id}
            agentName={d?.agent.name ?? ''}
            busy={busy}
            queued={inbox.length}
            onStop={() => cancel.mutate()}
            stopping={cancel.isPending}
            reply={reply}
            onReplyDone={() => setReply(null)}
            onSent={() => (stick.current = true)}
            starter={starter}
          />
        )}
      </div>
      {forwarding && <ForwardModal source={forwarding.source} preview={forwarding} onClose={() => setForwarding(null)} />}
      {openArtifact ? (
        <ArtifactPane key={openArtifact} id={openArtifact} version={openVersion} onVersion={(v) => showArtifact(openArtifact, v)} onClose={() => showArtifact(null)} />
      ) : (
        <aside aria-label={t('chat.runContext')} className="hidden w-[270px] shrink-0 flex-col gap-4 overflow-y-auto px-4 pt-4 pb-4 xl:flex">
          <h2 className="label-caps whitespace-nowrap">{t('chat.runContext')}</h2>
          {runDetails}
        </aside>
      )}
      {details && (
        <Modal title={t('chat.runContext')} width={420} onClose={() => setDetails(false)}>
          {runDetails}
        </Modal>
      )}
    </>
  )
}

/** Wide enough for an artifact beside the chat; narrower, it covers the chat instead. */
const BESIDE = '(min-width: 1024px)'

function ArtifactPane({ onClose, ...p }: { id: string; version: number | null; onVersion: (v: number | null) => void; onClose: () => void }) {
  if (useMedia(BESIDE)) return <ArtifactView {...p} onClose={onClose} className="w-[52%] max-w-[1100px] min-w-[420px] shrink-0" />
  return (
    <FullScreen label={t('artifact.preview')} onClose={onClose}>
      <ArtifactView {...p} onClose={onClose} className="h-full" />
    </FullScreen>
  )
}

/** Where the model's view of the conversation starts after a compaction. */
const hasWords = (m: ChatMessage) => m.content.some((b) => b.type === 'text' || b.type === 'image' || b.type === 'file')

/** Whether message i ends an agent's turn: the next message is the user writing, or there is none. */
function turnEnd(messages: ChatMessage[], i: number) {
  const m = messages[i]
  if (m.role === 'user' && hasWords(m)) return false
  const next = messages[i + 1]
  return !next || (next.role === 'user' && hasWords(next))
}

/** Reads a reply aloud, where the organization has a voice. */
function ListenButton({ id, text }: { id: string; text: string }) {
  const { org } = useOrg()
  const voice = useSpeechConfig(org.id).data?.voice
  const now = useAudio(`reply/${id}`)
  if (!voice?.enabled) return null
  const on = now?.state === 'playing' || now?.state === 'loading'
  return (
    <>
      <button type="button" className="flex cursor-pointer items-center gap-1.5 hover:text-fg" onClick={() => (on ? stopAudio() : void playAudio(`reply/${id}`, () => readAloud(org.id, text)))}>
        {now?.state === 'loading' ? <LoaderCircle size={13} className="animate-spin" /> : on ? <Square size={13} /> : <Volume2 size={13} />}
        {now?.state === 'loading' ? t('chat.preparingAudio') : on ? t('chat.stopListening') : t('chat.listen')}
      </button>
      {now?.state === 'error' && <span className="whitespace-normal text-err">{t('chat.listenFailed', { error: now.error ?? '' })}</span>}
    </>
  )
}

const TurnActions = memo(function TurnActions({ sessionId, messages, index, agentName, onReply, onForward }: { sessionId: string; messages: ChatMessage[]; index: number; agentName: string; onReply?: (q: Quoted) => void; onForward?: (f: { source: ForwardSource } & Omit<Quoted, 'id'>) => void }) {
  const nav = useNavigate()
  const qc = useQueryClient()
  const [copied, setCopied] = useState(false)
  const fork = useMutation({
    mutationFn: () => post<{ id: string }>(`/api/sessions/${sessionId}/fork`, { message_id: messages[index].id }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['sessions-org'] })
      nav(`/chat/${r.id}`)
    },
  })
  let start = index
  while (start > 0 && !(messages[start - 1].role === 'user' && hasWords(messages[start - 1]))) start--
  const text = messages
    .slice(start, index + 1)
    .filter((m) => m.role === 'assistant')
    .flatMap((m) => m.content.filter((b) => b.type === 'text').map((b) => (b as { text: string }).text.trim()))
    .filter(Boolean)
    .join('\n\n')
  return (
    <div id={`msg-${messages[index].id}`} className="-mt-1 flex flex-wrap items-center gap-x-4 text-[12px] whitespace-nowrap text-fg-3 [&>button]:min-h-6 pointer-coarse:[&>button]:min-h-10">
      {text && (
        <button
          type="button"
          className="flex cursor-pointer items-center gap-1.5 hover:text-fg"
          onClick={() => navigator.clipboard?.writeText(text).then(() => (setCopied(true), setTimeout(() => setCopied(false), 1500)))}
        >
          {copied ? <Check size={13} /> : <Copy size={13} />} {copied ? t('common.copied') : t('common.copy')}
        </button>
      )}
      {text && onReply && (
        <button type="button" className="flex cursor-pointer items-center gap-1.5 hover:text-fg" onClick={() => onReply({ id: messages[index].id, who: agentName, text })}>
          <Reply size={13} /> {t('chat.reply')}
        </button>
      )}
      {text && onForward && (
        <button type="button" className="flex cursor-pointer items-center gap-1.5 hover:text-fg" onClick={() => onForward({ source: { message: messages[index].id }, who: agentName, text })}>
          <ForwardIcon size={13} /> {t('chat.forward')}
        </button>
      )}
      {text && <ListenButton id={`${sessionId}/${messages[index].id}`} text={text} />}
      <button type="button" title={t('chat.forkHint')} disabled={fork.isPending} className="flex cursor-pointer items-center gap-1.5 hover:text-fg disabled:opacity-50" onClick={() => fork.mutate()}>
        <GitBranch size={13} /> {t('chat.fork')}
      </button>
      {fork.error && <ErrorText error={fork.error} />}
    </div>
  )
})

function ForkBanner({ from, at }: { from: NonNullable<SessionDetail['forked_from']>; at: string }) {
  const inner = (
    <>
      <GitBranch size={13} className="text-fg-3" />
      {t('chat.forkedFrom')} <span className="text-fg">{from.title || t('chat.new')}</span>
      <span className="text-fg-3">· {clock(at)}</span>
      {from.id && <span className="ml-auto">{t('chat.openOriginal')}</span>}
    </>
  )
  const cls = 'flex items-center gap-2 rounded-ui border border-line bg-surface px-3 py-2 text-[12.5px] text-fg-2'
  return from.id ? (
    <Link to={`/chat/${from.id}`} className={cx(cls, 'hover:text-fg')}>
      {inner}
    </Link>
  ) : (
    <div className={cls}>{inner}</div>
  )
}

function CompactionMark({ c }: { c: Compaction }) {
  const [open, setOpen] = useState(false)
  const vars = { before: compact(c.tokens_before), after: compact(c.tokens_after) }
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-3">
        <span className="h-px flex-1 bg-line" />
        <Layers size={12} className="text-fg-3" />
        <span className="min-w-0 text-center font-mono text-[11px] text-fg-3">{c.fallback ? t('chat.compactionFallback', vars) : t('chat.compaction', vars)}</span>
        <button type="button" className="shrink-0 cursor-pointer text-[12px] whitespace-nowrap text-fg-2 hover:text-fg" onClick={() => setOpen(!open)}>
          {open ? t('chat.compactionHide') : t('chat.compactionShow')}
        </button>
        <span className="h-px flex-1 bg-line" />
      </div>
      {open && <div className="rounded-ui border border-line bg-surface/40 px-4 py-3 text-[13px] leading-relaxed whitespace-pre-wrap text-fg-2">{c.summary}</div>}
    </div>
  )
}

const UserMessage = memo(function UserMessage({ m, onReply, onForward }: { m: ChatMessage; onReply?: (q: Quoted) => void; onForward?: (f: { source: ForwardSource } & Omit<Quoted, 'id'>) => void }) {
  const { me } = useOrg()
  const [copied, setCopied] = useState(false)
  const all = (m.content.filter((b) => b.type === 'text') as { text: string }[]).filter((b) => !isSessionStart(b.text))
  const framing = all.map((b) => parseFraming(b.text)).filter((f) => f !== null)
  const texts = all.filter((b) => !parseFraming(b.text))
  const imgs = m.content.filter((b) => b.type === 'image') as { media_type: string; data: string }[]
  const files = m.content.filter((b) => b.type === 'file') as FileBlock[]
  if (!texts.length && !imgs.length && !files.length && !framing.length) return null
  const said = texts
    .map((t) => t.text)
    .join('\n')
    // A subagent's instructions: show the task, not the framing around it.
    .replace(/^[\s\S]*?<task>\n([\s\S]*?)\n<\/task>\s*$/, '$1')
  const fwd = framing.find((f) => f.kind === 'forwarded')
  // What a reply to it or a forward of it quotes: its words, else what it forwarded.
  const quoted = said.trim() || fwd?.text || files.map((f) => `[${f.name}]`).join(' ')
  const tool = 'flex size-7 cursor-pointer items-center justify-center rounded-[4px] text-fg-3 hover:bg-raised hover:text-fg'
  return (
    <div id={`msg-${m.id}`} className="group flex items-start justify-end gap-2 rounded-[8px]">
      {quoted && (onReply || onForward) && (
        <span className="mt-2 hidden pointer-coarse:block">
          <RowMenu
            label={t('chat.messageActions')}
            items={[
              onReply && { label: t('chat.reply'), onClick: () => onReply({ id: m.id, who: me.name, text: quoted }) },
              onForward && { label: t('chat.forward'), onClick: () => onForward({ source: { message: m.id }, who: fwd && !said.trim() ? fwd.from : me.name, text: quoted }) },
              { label: t('common.copy'), onClick: () => void copyText(quoted).then((ok) => ok && announce(t('common.copied'))) },
            ]}
          />
        </span>
      )}
      {quoted && (onReply || onForward) && (
        <div className="mt-1 flex opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100 pointer-coarse:hidden">
          {onReply && (
            <button type="button" title={t('chat.reply')} aria-label={t('chat.reply')} className={tool} onClick={() => onReply({ id: m.id, who: me.name, text: quoted })}>
              <Reply size={14} />
            </button>
          )}
          {onForward && (
            <button type="button" title={t('chat.forward')} aria-label={t('chat.forward')} className={tool} onClick={() => onForward({ source: { message: m.id }, who: fwd && !said.trim() ? fwd.from : me.name, text: quoted })}>
              <ForwardIcon size={14} />
            </button>
          )}
          <button type="button" title={t('common.copy')} aria-label={t('common.copy')} className={tool} onClick={() => navigator.clipboard?.writeText(quoted).then(() => (setCopied(true), setTimeout(() => setCopied(false), 1500)))}>
            {copied ? <Check size={14} /> : <Copy size={14} />}
          </button>
        </div>
      )}
      <div className="flex max-w-[84%] min-w-0 flex-col gap-2 rounded-[16px] bg-ink px-4 py-2.5 text-[14px] leading-relaxed break-words whitespace-pre-wrap text-on-ink md:max-w-[80%]">
        {framing.map((f, k) =>
          f.kind === 'reply' ? (
            <QuoteCard key={`f${k}`} onInk who={f.from} text={f.text} onClick={() => showMessage(f.message)} className="min-w-[200px]" />
          ) : (
            <ForwardedBlock key={`f${k}`} onInk from={f.from} text={f.text} />
          ),
        )}
        {imgs.map((i, k) => (
          <img key={k} src={`data:${i.media_type};base64,${i.data}`} alt={t('chat.picture')} className="max-h-48 rounded" />
        ))}
        {files.length > 0 && (
          <div className="flex min-w-0 flex-col gap-1.5 md:min-w-[260px]">
            {files.map((f) => (
              <FileChip key={f.id} file={f} />
            ))}
          </div>
        )}
        {said && <div>{said}</div>}
      </div>
    </div>
  )
})

type ToolUse = Extract<Block, { type: 'tool_use' }>
interface Ctx {
  results: Record<string, Extract<Block, { type: 'tool_result' }>>
  live: Record<string, LiveTool>
  approvals: Record<string, Approval>
  children: Record<string, SubagentRun>
  messaged: Record<string, AgentMessageCall>
  durations: Record<string, number>
  /** The calls each script made, by the script's call. */
  scripted: Record<string, ScriptCall[]>
  /** The session's artifacts by the agent's name for them. */
  artifacts: Record<string, ArtifactInfo>
  openArtifact: string | null
  onArtifact: (id: string, version?: number | null) => void
}
/** One step of the agent's work: folded together with its neighbours, like Claude does. */
type Step = { key: string; kind: 'thinking'; text: string } | { key: string; kind: 'tool'; tool: ToolUse; live?: LiveTool }
type Item =
  | { key: string; kind: 'step'; step: Step }
  | { key: string; kind: 'text'; text: string; growing?: boolean }
  | { key: string; kind: 'other'; el: ReactNode; user?: boolean }
type Shown = Item | { key: string; kind: 'group'; items: (Step | { key: string; kind: 'text'; text: string })[]; active: boolean }

/** The visible text of a provider's reasoning block, when it has one. */
function thought(b: Block): string | null {
  if (b.type !== 'opaque') return null
  const r = b.raw as Record<string, any> | null
  if (!r || typeof r !== 'object') return null
  if (r.type === 'thinking' && typeof r.thinking === 'string') return r.thinking
  if (r.type === 'redacted_thinking') return ''
  if (r.type === 'reasoning') return Array.isArray(r.summary) ? r.summary.map((s: any) => s?.text ?? '').filter(Boolean).join('\n\n') : ''
  if (r.kind === 'reasoning' || r.reasoningContent) return r.reasoningContent?.reasoningText?.text ?? r.text ?? ''
  return null
}

interface Told {
  sessionId: string
  messages: ChatMessage[]
  compactions: Compaction[]
  busy: boolean
  actions: boolean
  ctx: Ctx
  agentName: string
  onReply?: (q: Quoted) => void
  onForward?: (f: { source: ForwardSource } & Omit<Quoted, 'id'>) => void
}

/** What the messages of a conversation show. */
function told({ sessionId, messages, compactions, busy, actions, ctx, agentName, onReply, onForward }: Told): Item[] {
  const nodes: Item[] = []
  messages.forEach((m, i) => {
    for (const c of compactions.filter((c) => c.through_message_id === m.id)) nodes.push({ key: `c${c.id}`, kind: 'other', el: <CompactionMark c={c} /> })
    if (m.role === 'user') {
      // Messages other agents wrote, each a header block and its text, come out of the person's.
      const { agents, rest } = fromAgents(m)
      agents.forEach((a, k) => nodes.push({ key: `u${m.id}.a${k}`, kind: 'other', el: <AgentMessage from={a.from} conversation={a.conversation === sessionId ? null : a.conversation} text={a.text} id={k === 0 ? m.id : undefined} />, user: true }))
      if (hasWords(rest)) nodes.push({ key: `u${m.id}`, kind: 'other', el: <UserMessage m={rest} onReply={actions ? onReply : undefined} onForward={actions ? onForward : undefined} />, user: true })
    } else {
      // What the agent sent here from another of its sessions: the header block, then its text.
      const sender = m.content.map((b) => (b.type === 'text' ? parseSender(b.text) : null)).find((x) => x?.kind === 'sent')
      if (sender?.kind === 'sent') {
        const text = m.content.filter((b) => b.type === 'text' && !parseSender(b.text)).map((b) => (b as { text: string }).text).join('\n\n')
        nodes.push({ key: `m${m.id}`, kind: 'other', el: <SentFrom session={sender.session} kind={sender.sessionKind} title={sender.title} text={text} /> })
        return
      }
      m.content.forEach((b, k) => {
        const key = `m${m.id}.${k}`
        const th = thought(b)
        if (th !== null) {
          if (th.trim()) nodes.push({ key, kind: 'step', step: { key, kind: 'thinking', text: th } })
        } else if (b.type === 'text') {
          if (b.text.trim()) nodes.push({ key, kind: 'text', text: b.text })
        } else if (b.type === 'tool_use' && b.name === 'delegate_task') {
          nodes.push({ key: b.id, kind: 'other', el: <DelegateCard input={b.input} result={ctx.results[b.id]} child={ctx.children[b.id]} /> })
        } else if (b.type === 'tool_use' && b.name === 'message' && isSaid(b, ctx)) {
          // Written to whoever the agent talks with here: it reads as what the agent says.
          nodes.push({ key: b.id, kind: 'other', el: <Markdown text={String(b.input.text ?? '')} /> })
        } else if (b.type === 'tool_use' && b.name === 'message' && ctx.messaged[b.id]) {
          nodes.push({ key: b.id, kind: 'other', el: <MessageCard input={b.input} to={ctx.messaged[b.id]} /> })
        } else if (b.type === 'tool_use' && b.name === 'message_agent') {
          nodes.push({ key: b.id, kind: 'other', el: <MessageAgentCard input={b.input} result={ctx.results[b.id]} to={ctx.messaged[b.id]} /> })
        } else if (b.type === 'tool_use' && isArtifactCall(b.name, b.input) && !(ctx.results[b.id]?.is_error ?? ctx.live[b.id]?.result?.is_error)) {
          nodes.push({ key: b.id, kind: 'other', el: <ArtifactCall tool={b} ctx={ctx} /> })
        } else if (b.type === 'tool_use' && (b.name === 'send_file' || b.name === 'speak') && !(ctx.results[b.id]?.is_error ?? ctx.live[b.id]?.result?.is_error)) {
          nodes.push({ key: b.id, kind: 'other', el: <SentFiles tool={b.name} input={b.input} result={ctx.results[b.id]} live={ctx.live[b.id]} /> })
        } else if (b.type === 'tool_use') {
          nodes.push({ key: b.id, kind: 'step', step: { key: b.id, kind: 'tool', tool: b } })
          // A widget or component the agent made or changed shows under its call.
          const card = b.name === 'widget' && widgetCard(b.input.action, ctx.results[b.id], ctx.live[b.id])
          if (card) nodes.push({ key: `${b.id}-widget`, kind: 'other', el: card })
        }
      })
    }
    if (actions && turnEnd(messages, i) && !(busy && i === messages.length - 1)) nodes.push({ key: `a${m.id}`, kind: 'other', el: <TurnActions sessionId={sessionId} messages={messages} index={i} agentName={agentName} onReply={onReply} onForward={onForward} /> })
  })
  return nodes
}

/** The tool calls going on that are not in a message yet. */
function goingOn(messages: ChatMessage[], ctx: Ctx): Item[] {
  const calls = Object.entries(ctx.live).filter(([, l]) => l.name)
  if (!calls.length) return []
  const known = new Set(messages.flatMap((m) => m.content.map((b) => (b.type === 'tool_use' ? b.id : ''))))
  return calls
    .filter(([id]) => !known.has(id))
    .map(([id, l]): Item => {
      const tool: ToolUse = { type: 'tool_use', id, name: l.name, input: l.input ?? {} }
      return isArtifactCall(l.name, l.input) && !l.result?.is_error ? { key: id, kind: 'other', el: <ArtifactCall tool={tool} ctx={ctx} /> } : { key: id, kind: 'step', step: { key: id, kind: 'tool', tool, live: l } }
    })
}

/** How much of a conversation is drawn at a time, from its end back. */
const AT_ONCE = 50

/** The first thing of a conversation that is in view, and where. */
function inView(scroller: HTMLElement | null | undefined) {
  if (!scroller) return null
  const { top } = scroller.getBoundingClientRect()
  for (const el of scroller.firstElementChild?.children ?? []) {
    const at = el.getBoundingClientRect()
    if (at.bottom > top) return { el, top: at.top }
  }
  return null
}

/**
 * How many of `total` parts of a conversation to draw. It opens at its end, so that is there at
 * once however long the conversation is; the rest follows above it, bit by bit, and what the
 * person looks at stays where it is.
 */
function useFill(total: number, scroller?: RefObject<HTMLElement | null>) {
  const [drawn, setDrawn] = useState(scroller ? AT_ONCE : Infinity)
  useEffect(() => {
    if (!total || drawn === Infinity) return
    const next = setTimeout(() => {
      const el = scroller?.current
      const was = inView(el)
      flushSync(() => setDrawn(drawn < total ? drawn + AT_ONCE : Infinity))
      // Not left to the browser: it does not do it at the very top, and Safari not at all.
      if (el && was?.el.isConnected) el.scrollTop += was.el.getBoundingClientRect().top - was.top
    }, 16) // a frame, so that the page keeps up with the person
    return () => clearTimeout(next)
  }, [drawn, total, scroller])
  return drawn
}

/**
 * The conversation, with the agent's thinking and tool calls folded into one line per run
 * of steps (text between two steps goes inside; the answer after the last one stays out).
 */
function Transcript({ writing, onWriting, working, scroller, ...p }: Told & { writing?: Writing; onWriting?: () => void; working: ReactNode; scroller?: RefObject<HTMLElement | null> }) {
  const { thinking, text } = useWritten(writing)
  useLayoutEffect(() => onWriting?.(), [onWriting, thinking, text])
  const { sessionId, messages, compactions, busy, actions, ctx, agentName, onReply, onForward } = p
  // The same elements until something in them changes: React then passes over all of them
  // while the answer grows below.
  const before = useMemo(() => told({ sessionId, messages, compactions, busy, actions, ctx, agentName, onReply, onForward }), [sessionId, messages, compactions, busy, actions, ctx, agentName, onReply, onForward])
  const calls = useMemo(() => goingOn(messages, ctx), [messages, ctx])
  const nodes = [...before]
  // What the model is producing right now.
  if (thinking.trim()) nodes.push({ key: 'live-thinking', kind: 'step', step: { key: 'live-thinking', kind: 'thinking', text: thinking } })
  if (text) nodes.push({ key: 'live-text', kind: 'text', text, growing: true })
  nodes.push(...calls)

  const out: Shown[] = []
  let group: Extract<Shown, { kind: 'group' }> | null = null
  let held: Extract<Item, { kind: 'text' }>[] = []
  const flush = () => {
    if (group) out.push(group)
    out.push(...held)
    group = null
    held = []
  }
  for (const n of nodes) {
    if (n.kind === 'step') {
      if (group) group.items.push(...held, n.step)
      else group = { key: `g${n.key}`, kind: 'group', items: [n.step], active: false }
      held = []
    } else if (n.kind === 'text') {
      if (group) held.push(n)
      else out.push(n)
    } else {
      flush()
      out.push(n)
    }
  }
  flush()
  // The group still being worked on: the last one, with no message from a person after it.
  const lastUser = out.map((n) => n.kind === 'other' && !!n.user).lastIndexOf(true)
  const lastGroup = out.map((n) => n.kind === 'group').lastIndexOf(true)
  const activeGroup = busy && lastGroup > lastUser
  if (activeGroup) (out[lastGroup] as Extract<Shown, { kind: 'group' }>).active = true
  const drawn = useFill(out.length, scroller)

  return (
    <>
      {out.slice(-drawn).map((n) =>
        n.kind === 'group' ? (
          <Steps key={n.key} items={n.items} active={n.active} ctx={ctx} />
        ) : n.kind === 'text' ? (
          <Markdown key={n.key} text={n.text} growing={n.growing} />
        ) : n.kind === 'other' ? (
          <Fragment key={n.key}>{n.el}</Fragment>
        ) : null,
      )}
      {!activeGroup && !text && working}
    </>
  )
}

/** An artifact call that makes a version (not one that only reads it); while its input streams, it is one too. */
const isArtifactCall = (name: string, input?: Record<string, unknown>) => name === 'artifact' && input?.action !== 'view'

function ArtifactCall({ tool, ctx }: { tool: ToolUse; ctx: Ctx }) {
  const a = ctx.artifacts[String(tool.input.id ?? '').trim().toLowerCase()]
  const done = !!(ctx.results[tool.id] || ctx.live[tool.id]?.result)
  const version = a?.calls?.[tool.id]
  return (
    <ArtifactCard
      title={a?.title ?? String(tool.input.title ?? tool.input.id ?? '')}
      kind={a?.kind ?? String(tool.input.type ?? 'html')}
      language={a?.language}
      version={version}
      running={!done}
      selected={!!a && ctx.openArtifact === a.id}
      onOpen={a ? () => ctx.onArtifact(a.id, version && version !== a.version ? version : null) : undefined}
    />
  )
}

const READS = ['read_file', 'glob', 'grep']
const EDITS = ['write_file', 'edit_file']

/** A run of thinking and tool calls behind one line that says what happened. */
const Steps = memo(function Steps({ items, active, ctx }: { items: (Step | { key: string; kind: 'text'; text: string })[]; active: boolean; ctx: Ctx }) {
  const tools = items.filter((s) => s.kind === 'tool') as Extract<Step, { kind: 'tool' }>[]
  const failed = tools.filter((s) => ctx.results[s.tool.id]?.is_error ?? ctx.live[s.tool.id]?.result?.is_error).length
  const waitingOn = tools.map((s) => ctx.approvals[s.tool.id]).find((a, i) => a?.status === 'pending' && !ctx.results[tools[i].tool.id] && !ctx.live[tools[i].tool.id]?.result)
  const waiting = !!waitingOn
  const [open, setOpen] = useState<boolean | null>(null)
  const expanded = open ?? (active || waiting)
  const count = (pick: (n: string) => boolean) => tools.filter((s) => pick(s.tool.name)).length
  const n = { commands: count((x) => x === 'bash'), read: count((x) => READS.includes(x)), edited: count((x) => EDITS.includes(x)) }
  const planned = count((x) => x === 'update_plan')
  const other = tools.length - n.commands - n.read - n.edited - planned
  const last = items[items.length - 1]
  const parts = [
    items.some((s) => s.kind === 'thinking') ? (active && last.kind === 'thinking' ? t('chat.steps.thinking') : t('chat.steps.thought')) : '',
    planned ? t('chat.steps.planned') : '',
    ...(['commands', 'read', 'edited'] as const).map((k) => (n[k] ? tr(`chat.steps.${k}`, n[k] === 1 ? 'one' : 'other', { n: n[k] }) : '')),
    other ? tr('chat.steps.tools', other === 1 ? 'one' : 'other', { n: other }) : '',
  ].filter(Boolean)
  const line = parts.join(', ')
  const ms = tools.reduce((sum, s) => sum + (ctx.live[s.tool.id]?.result?.duration_ms ?? ctx.durations[s.tool.id] ?? 0), 0)
  return (
    <div className="flex flex-col gap-2.5">
      <button type="button" aria-expanded={expanded} onClick={() => setOpen(!expanded)} className="flex min-h-6 w-fit max-w-full cursor-pointer items-center gap-2 text-left text-fg-2 hover:text-fg">
        {expanded ? <ChevronDown size={14} className="shrink-0 text-fg-3" /> : <ChevronRight size={14} className="shrink-0 text-fg-3" />}
        <span className="truncate text-[13px]">{line.charAt(0).toUpperCase() + line.slice(1)}</span>
        {waitingOn && <Tag tone="warn" className="h-[20px]">{isHumanRequest(waitingOn) ? tr('human.needs', waitingOn.kind ?? '') : t('approval.needs')}</Tag>}
        {failed > 0 && <span className="shrink-0 font-mono text-[11px] text-err">{t('chat.steps.failed', { n: failed })}</span>}
        <span className={cx('shrink-0 font-mono text-[11px] text-fg-3', active && 'animate-pulse')}>{active ? t('chat.working') : ms >= 1000 ? duration(ms) : ''}</span>
      </button>
      {expanded && (
        <div className="flex min-w-0 flex-col gap-2.5 border-line-strong md:ml-[6px] md:border-l md:pl-[14px]">
          {items.map((s) =>
            s.kind === 'thinking' ? (
              <Thinking key={s.key} text={s.text} />
            ) : s.kind === 'text' ? (
              <div key={s.key} className="text-fg-2 [&_p]:text-[13px]">
                <Markdown text={s.text} />
              </div>
            ) : (
              <ToolCard key={s.key} name={s.tool.name} input={s.tool.input} result={ctx.results[s.tool.id]} live={s.live ?? ctx.live[s.tool.id]} approval={ctx.approvals[s.tool.id]} calls={ctx.scripted[s.tool.id]} folded />
            ),
          )}
        </div>
      )}
    </div>
  )
}, (a, b) => a.active === b.active && a.ctx === b.ctx && a.items.length === b.items.length && a.items.every((x, i) => x === b.items[i]))

function Thinking({ text }: { text: string }) {
  const [all, setAll] = useState(false)
  const long = text.length > 600
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-1.5 text-[12px] text-fg-3">
        <Brain size={13} /> {t('chat.steps.thinking')}
      </div>
      <div className={cx('text-[13px] leading-relaxed whitespace-pre-wrap text-fg-3', long && !all && 'line-clamp-6')}>{text.trim()}</div>
      {long && (
        <button type="button" className="w-fit cursor-pointer text-[12px] text-fg-3 hover:text-fg" onClick={() => setAll(!all)}>
          {all ? t('chat.steps.less') : t('chat.steps.more')}
        </button>
      )}
    </div>
  )
}

type FileBlock = Extract<Block, { type: 'file' }>

function fileIcon(name: string, type: string, size = 14) {
  if (type.startsWith('image/')) return <ImageIcon size={size} />
  if (/\.(csv|tsv|xlsx?|ods)$/i.test(name) || type.includes('spreadsheet') || type === 'text/csv') return <FileSpreadsheet size={size} />
  if (/\.(zip|tar|gz|tgz|bz2|xz|7z|rar)$/i.test(name) || /zip|tar|compressed|archive/.test(type)) return <FileArchive size={size} />
  return <FileText size={size} />
}

/** An attached file in a sent message: downloads it, and says where the agent has it. */
function FileChip({ file }: { file: FileBlock }) {
  const where = file.path ? t('chat.fileOn', { vm: file.computer ?? '', path: file.path }) : file.error ? t('chat.fileNotPlaced', { error: file.error }) : undefined
  return (
    <a
      href={`/api/attachments/${file.id}`}
      download={file.name}
      title={where ? `${t('chat.download')} · ${where}` : t('chat.download')}
      className="flex items-center gap-2 rounded-[6px] border border-on-ink/15 bg-on-ink/[0.06] px-2.5 py-1.5 whitespace-nowrap text-on-ink hover:bg-on-ink/10"
    >
      {fileIcon(file.name, file.media_type)}
      <span className="min-w-0 truncate text-[12.5px] font-medium">{file.name}</span>
      <span className="font-mono text-[11px] opacity-60">{fileSize(file.size)}</span>
      {file.error && <TriangleAlert size={13} className="text-warn" />}
      <Download size={13} className="ml-auto opacity-70" />
    </a>
  )
}

function ServerPicture({ path, alt }: { path: string; alt: string }) {
  return <img src={useServerPicture(path)} alt={alt} className="mx-auto max-h-[280px] object-contain" />
}

type SentPart = Extract<ToolResultPart, { type: 'file' }>

/** A send_file or speak call: the file the agent sent, to download (pictures show a preview, audio plays). */
function SentFiles({ tool, input, result, live }: { tool: string; input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; live?: LiveTool }) {
  const files = (result?.content.filter((p) => p.type === 'file') as SentPart[] | undefined) ?? live?.result?.files
  if (!files) {
    const name = String(input.name || String(input.path ?? '').split('/').pop() || '')
    return (
      <div className="flex h-[54px] w-full max-w-[440px] items-center gap-2.5 rounded-ui border border-line-strong px-3 text-[13px] text-fg-2">
        <span className="text-fg-3">{fileIcon(name, '', 16)}</span>
        <span className="animate-pulse">{tool === 'speak' ? t('chat.makingVoice') : t('chat.sendingFile', { name })}</span>
      </div>
    )
  }
  return (
    <>
      {files.map((f) => {
        const href = `/api/attachments/${f.id}`
        const ext = f.name.includes('.') ? f.name.split('.').pop()!.toUpperCase() : f.media_type
        return (
          <div key={f.id} className="w-full max-w-[440px] overflow-hidden rounded-ui border border-line-strong">
            {f.media_type.startsWith('image/') && (
              <a href={href} download={f.name} className="block border-b border-line bg-surface">
                <ServerPicture path={href} alt={f.name} />
              </a>
            )}
            <div className="flex items-center gap-2.5 px-3 py-2.5">
              {f.media_type.startsWith('audio/') ? (
                <AudioBar id={f.id} name={f.name} className="min-w-0 flex-1" />
              ) : (
                <>
                  <span className="flex size-[34px] shrink-0 items-center justify-center rounded-[6px] bg-surface text-fg-2">{fileIcon(f.name, f.media_type, 16)}</span>
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-[13px] font-medium">{f.name}</p>
                    <p className="truncate font-mono text-[11px] text-fg-3">{[ext, fileSize(f.size), live?.vm].filter(Boolean).join(' · ')}</p>
                  </div>
                </>
              )}
              <a href={href} download={f.name} className="flex h-7 shrink-0 items-center gap-1.5 rounded-[6px] border border-line-strong px-2.5 text-[12.5px] hover:bg-surface">
                <Download size={13} /> {t('chat.download')}
              </a>
            </div>
          </div>
        )
      })}
    </>
  )
}

/** A delegate_task call: the subagent's task, its progress and its answer. */
function DelegateCard({ input, result: given, child }: { input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; child?: SubagentRun }) {
  const [open, setOpen] = useState(false)
  const said = given?.content.filter((p) => p.type === 'text').map((p) => (p as { text: string }).text).join('\n') ?? ''
  // The call was answered while the subagent goes on; its result takes this one's place.
  const going = said.startsWith('This subagent is still working.')
  const [result, text] = going ? [undefined, ''] : [given, said]
  const answer = result?.is_error ? text : text.replace(/^.*?\n\n/s, '')
  const status = result ? (result.is_error ? 'error' : 'done') : child ? (child.status === 'running' ? 'running' : child.status) : 'running'
  const tone = status === 'running' ? 'text-run' : status === 'error' ? 'text-err' : 'text-ok'
  return (
    <div className="overflow-hidden rounded-ui border border-line-strong">
      <div className="flex h-[38px] items-center gap-2.5 bg-surface/60 px-3">
        <GitFork size={14} className="text-fg-2" />
        <span className="font-mono text-[13px]">delegate_task</span>
        <Tag className="h-[20px]">{String(input.agent ?? child?.agent ?? t('chat.self'))}</Tag>
        {typeof input.step === 'number' && <Tag className="h-[20px] border-run/70 text-run">{t('chat.planStep', { n: input.step })}</Tag>}
        <span className="ml-auto flex items-center gap-3 font-mono text-[11.5px] text-fg-3">
          {child && child.turns > 0 && `${child.turns === 1 ? t('chat.turn') : t('chat.turns', { n: child.turns })} · ${compact(child.tokens)}`}
          <span className={cx('flex items-center gap-1.5', tone)}>
            <span className={cx('size-[6px] rounded-full bg-current', status === 'running' && 'animate-pulse')} />
            {tr('subagent', status)}
          </span>
        </span>
      </div>
      <div className="flex flex-col gap-2 border-t border-line px-3 py-3 font-mono text-[12.5px] leading-relaxed">
        <div className={cx('whitespace-pre-wrap text-fg', !open && 'line-clamp-3')}>{String(input.task ?? '')}</div>
        {answer && (
          <button type="button" onClick={() => setOpen(!open)} className={cx('cursor-pointer text-left whitespace-pre-wrap', result?.is_error ? 'text-err' : 'text-fg-2', !open && 'line-clamp-3')}>
            {answer}
          </button>
        )}
      </div>
      <div className="flex items-center gap-2 border-t border-line px-3 py-2 font-mono text-[11.5px] text-fg-3">
        {Array.isArray(input.tools) ? (input.tools as string[]).join(' · ') : t('chat.allTools')}
        {child && (
          <Link to={`/chat/${child.id}`} className="ml-auto flex items-center gap-1 font-sans text-[12.5px] text-fg-2 hover:text-fg">
            {t('chat.openSession')} <ArrowUpRight size={13} />
          </Link>
        )}
      </div>
    </div>
  )
}

/** A message call to whoever the agent talks with in the session (no `to`, or the agent that wrote to it), that went through. */
function isSaid(b: ToolUse, ctx: Ctx) {
  if (b.input.action === 'list' || ctx.messaged[b.id]) return false
  const r = ctx.results[b.id] ?? (ctx.live[b.id]?.result ? { is_error: ctx.live[b.id].result!.is_error } : undefined)
  return !!r && !r.is_error && typeof b.input.text === 'string'
}

/** The messages other agents wrote in a user message (`<agent_message …>` and the text after it), and the rest. */
function fromAgents(m: ChatMessage): { agents: { from: string; conversation: string; text: string }[]; rest: ChatMessage } {
  const agents: { from: string; conversation: string; text: string }[] = []
  const rest: Block[] = []
  for (let i = 0; i < m.content.length; i++) {
    const b = m.content[i]
    const s = b.type === 'text' ? parseSender(b.text) : null
    if (s?.kind === 'agent') {
      const next = m.content[i + 1]
      const text = next?.type === 'text' && !parseSender(next.text) ? next.text : ''
      if (text) i++
      agents.push({ from: s.from, conversation: s.conversation, text })
    } else rest.push(b)
  }
  return { agents, rest: agents.length ? { ...m, content: rest } : m }
}

/** The id of the org's agent with this name, for its character. */
function useAgentId(name: string) {
  const { org } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`), staleTime: 30000 })
  return agents.data?.find((a) => a.name === name)?.id
}

/** A message another agent wrote to this one (its answer, or something it had to say). */
function AgentMessage({ from, conversation, text, id }: { from: string; conversation: string | null; text: string; id?: number }) {
  const aid = useAgentId(from)
  return (
    <div id={id ? `msg-${id}` : undefined} className="flex flex-col gap-2 rounded-[8px] border border-line-strong bg-surface px-3.5 py-2.5">
      <div className="flex items-center gap-2">
        <AgentCharacter id={aid} size={20} />
        <span className="text-[13px] font-semibold">{from}</span>
        <span className="font-mono text-[11px] text-fg-3">{t('chat.agentKind')}</span>
        {conversation && (
          <Link to={`/chat/${conversation}`} className="ml-auto flex items-center gap-1 text-[12px] text-fg-2 hover:text-fg">
            {t('chat.openConversation')} <ArrowUpRight size={12} />
          </Link>
        )}
      </div>
      <Markdown text={text} />
    </div>
  )
}

/** What the agent sent to this conversation from another of its sessions. */
function SentFrom({ session, kind, title, text }: { session: string; kind: string; title: string; text: string }) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center gap-1.5 font-mono text-[11px] text-fg-3">
        <CornerDownRight size={12} />
        <span className="min-w-0 truncate">{t('chat.sentFrom', { title: title || t('chat.untitled'), kind })}</span>
        <Link to={`/chat/${session}`} className="flex shrink-0 items-center gap-0.5 font-sans text-[11.5px] text-fg-2 hover:text-fg">
          {t('chat.open')} <ArrowUpRight size={11} />
        </Link>
      </div>
      <div className="border-l-2 border-line-strong pl-2.5">
        <Markdown text={text} />
      </div>
    </div>
  )
}

/** A message call to another agent or to another of the agent's sessions: where it went and what it said. */
function MessageCard({ input, to }: { input: Record<string, unknown>; to: AgentMessageCall }) {
  const [open, setOpen] = useState(false)
  const agent = to.kind !== 'session'
  const aid = useAgentId(agent ? to.agent : '')
  return (
    <div className="overflow-hidden rounded-ui border border-line-strong">
      <div className="flex h-[38px] items-center gap-2.5 bg-surface/60 px-3">
        <Send size={14} className="text-fg-2" />
        <span className="font-mono text-[13px]">message</span>
        <span className="flex h-[20px] min-w-0 items-center gap-1.5 rounded-[4px] border border-line-strong px-2 font-mono text-[11px] text-fg-2">
          {agent ? <AgentCharacter id={aid} size={14} /> : <MessagesSquare size={12} />}
          <span className="truncate">{to.agent}</span>
        </span>
        {input.new_conversation === true && <span className="font-mono text-[11.5px] text-fg-3">{t('chat.newConversation')}</span>}
        <span className="ml-auto flex items-center gap-1.5 font-mono text-[11.5px] text-ok">
          <span className="size-[6px] rounded-full bg-current" />
          {t('chat.messageSent')}
        </span>
      </div>
      <button type="button" onClick={() => setOpen(!open)} className={cx('block w-full cursor-pointer border-t border-line px-3 py-3 text-left text-[13px] leading-relaxed whitespace-pre-wrap text-fg', !open && 'line-clamp-4')}>
        {String(input.text ?? '')}
      </button>
      <div className="flex items-center gap-3 border-t border-line px-3 py-2">
        <span className="font-mono text-[11px] text-fg-3">{agent ? t('chat.answerComesHere') : t('chat.noRunThere')}</span>
        {to.session && (
          <Link to={`/chat/${to.session}`} className="ml-auto flex items-center gap-1 text-[12.5px] text-fg-2 hover:text-fg">
            {agent ? t('chat.openConversation') : t('chat.openChat')} <ArrowUpRight size={13} />
          </Link>
        )}
      </div>
    </div>
  )
}

/** A message_agent call (before the message tool): what it wrote to the other agent, and the answer. */
function MessageAgentCard({ input, result, to }: { input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; to?: AgentMessageCall }) {
  const [open, setOpen] = useState(false)
  const text = result?.content.filter((p) => p.type === 'text').map((p) => (p as { text: string }).text).join('\n') ?? ''
  // The result starts "<name> answered:" before the answer itself.
  const answer = result?.is_error ? text : text.replace(/^.*? answered:\n\n/s, '')
  const status = result ? (result.is_error ? 'error' : 'done') : 'running'
  const tone = status === 'running' ? 'text-run' : status === 'error' ? 'text-err' : 'text-ok'
  return (
    <div className="overflow-hidden rounded-ui border border-line-strong">
      <div className="flex h-[38px] items-center gap-2.5 bg-surface/60 px-3">
        <MessagesSquare size={14} className="text-fg-2" />
        <span className="font-mono text-[13px]">message_agent</span>
        <Tag className="h-[20px]">{String(input.agent ?? to?.agent ?? '')}</Tag>
        {input.new_conversation === true && <span className="font-mono text-[11.5px] text-fg-3">{t('chat.newConversation')}</span>}
        <span className={cx('ml-auto flex items-center gap-1.5 font-mono text-[11.5px]', tone)}>
          <span className={cx('size-[6px] rounded-full bg-current', status === 'running' && 'animate-pulse')} />
          {status === 'running' ? t('chat.agentAnswering') : status === 'error' ? t('chat.agentRefused') : t('chat.agentAnswered')}
        </span>
      </div>
      <div className="flex flex-col gap-2 border-t border-line px-3 py-3 text-[13px] leading-relaxed">
        <div className={cx('whitespace-pre-wrap text-fg', !open && 'line-clamp-3')}>{String(input.message ?? '')}</div>
        {answer && (
          <button type="button" onClick={() => setOpen(!open)} className={cx('cursor-pointer border-l-2 border-line-strong pl-3 text-left whitespace-pre-wrap', result?.is_error ? 'text-err' : 'text-fg-2', !open && 'line-clamp-4')}>
            {answer}
          </button>
        )}
      </div>
      {to?.session && (
        <div className="flex items-center border-t border-line px-3 py-2">
          <Link to={`/chat/${to.session}`} className="ml-auto flex items-center gap-1 text-[12.5px] text-fg-2 hover:text-fg">
            {t('chat.openConversation')} <ArrowUpRight size={13} />
          </Link>
        </div>
      )}
    </div>
  )
}

const toolIcon = (name: string) =>
  name === 'widget' ? <LayoutDashboard size={15} /> : name === 'request_secret' ? <KeyRound size={15} /> : name === 'request_takeover' ? <Hand size={15} /> : name === 'bash' ? <SquareTerminal size={15} /> : name === 'script' ? <FileCode size={15} /> : ['read_file', 'write_file', 'edit_file', 'glob', 'grep'].includes(name) ? <FileText size={15} /> : name === 'browser' ? <Globe size={15} /> : name === 'computer' ? <Monitor size={15} /> : name === 'mcp' || name.startsWith('mcp__') ? <Plug size={15} /> : name === 'memory' || name === 'long_term_memory' ? <Brain size={15} /> : name === 'session_history' ? <History size={15} /> : name.includes('vm') ? <Server size={15} /> : <Wrench size={15} />

function ToolCard({ name, input, result, live, approval, calls, folded }: { calls?: ScriptCall[]; name: string; input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; live?: LiveTool; approval?: Approval; folded?: boolean }) {
  const parts: ToolResultPart[] | undefined = result?.content ?? (live?.result ? [{ type: 'text', text: live.result.text }, ...live.result.images.map((i) => ({ type: 'image' as const, ...i }))] : undefined)
  const isError = result?.is_error ?? live?.result?.is_error
  const done = !!parts
  const hasImage = parts?.some((p) => p.type === 'image')
  const [open, setOpen] = useState<boolean | null>(null)
  const waiting = approval?.status === 'pending' && !done
  const phone = useMedia(PHONE)
  // A secret or the screen: the person answers in the card, not with Approve.
  const human = isHumanRequest(approval)
  // Inside a folded group the group is what opens; a card there opens itself only when it needs a look.
  const expanded = open ?? (hasImage || (name === 'bash' && !folded) || !!isError || waiting)
  const text = parts?.filter((p) => p.type === 'text').map((p) => (p as { text: string }).text).join('\n') ?? ''
  const head = summary(name, input)

  return (
    <div className={cx('overflow-hidden rounded-ui border', waiting ? 'border-warn/70' : 'border-line-strong')}>
      <button type="button" aria-expanded={expanded} onClick={() => setOpen(!expanded)} className="flex h-[38px] w-full cursor-pointer items-center gap-2.5 bg-surface/60 px-3 text-left focus-visible:outline-offset-[-2px] pointer-coarse:h-11">
        <span aria-hidden className="text-fg-2">{toolIcon(name)}</span>
        <span className="font-mono text-[13px]">{name.replace(/^mcp__/, '')}</span>
        {live?.vm && <Tag className="h-[20px]">{live.vm}</Tag>}
        {waiting && <Tag tone="warn" className="h-[20px]">{human ? tr('human.needs', approval!.kind ?? '') : t('approval.needs')}</Tag>}
        {!expanded && head && <span className="min-w-0 flex-1 truncate font-mono text-[12px] text-fg-3">{head}</span>}
        <span className="ml-auto flex items-center gap-2 font-mono text-[12px] text-fg-3">
          {live?.result && duration(live.result.duration_ms)}
          {waiting ? <Hourglass size={14} aria-hidden className="text-warn" /> : !done ? <span className="animate-pulse">{t('chat.toolRunning')}</span> : isError ? <X size={14} aria-label={tr('status', 'failed')} className="text-err" /> : <Check size={14} aria-label={tr('status', 'done')} className="text-ok" />}
          {expanded ? <ChevronUp size={14} /> : <ChevronDown size={14} />}
        </span>
      </button>
      {expanded && !(human && waiting) && (
        <div className="flex flex-col gap-2 border-t border-line px-3 py-3 font-mono text-[12.5px] leading-relaxed">
          {waiting && name !== 'bash' && name !== 'script' ? (
            <CallPreview tool={name} input={input} />
          ) : name === 'bash' ? (
            <div className="break-words whitespace-pre-wrap text-fg">$ {String(input.command ?? '')}</div>
          ) : name === 'script' ? (
            <>
              {head && <div className="text-fg-3">{t('script.uses', { tools: head })}</div>}
              <div className="max-h-[320px] overflow-auto whitespace-pre text-fg">{String(input.code ?? '')}</div>
              {!!calls?.length && <ScriptCalls calls={calls} done={done} />}
            </>
          ) : (
            <div className="break-all whitespace-pre-wrap text-fg-2">{head || JSON.stringify(input, null, 1)}</div>
          )}
          {text && <div className={cx('max-h-[320px] overflow-y-auto whitespace-pre-wrap', isError ? 'text-err' : 'text-fg-2')}>{text}</div>}
          {parts
            ?.filter((p) => p.type === 'image')
            .map((p, i) => {
              const img = p as { media_type: string; data: string }
              return <img key={i} src={`data:${img.media_type};base64,${img.data}`} alt={t('chat.toolPicture')} className="max-h-[360px] w-fit rounded border border-line" />
            })}
        </div>
      )}
      {approval && human && (waiting ? (
        <div className="border-t border-warn/40">
          <HumanRequest a={approval} />
        </div>
      ) : (
        <div className="flex items-center gap-3 border-t border-line px-3 py-2">
          <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-fg-3">
            {approval.status === 'pending' ? tr('human.needs', approval.kind ?? '') : requestOutcome(approval)}
            {approval.note ? ` · ${approval.note}` : ''}
          </span>
        </div>
      ))}
      {approval && !human && (
        <div className={cx('flex items-center gap-3 border-t border-line px-3 py-2', waiting && 'max-md:flex-col max-md:items-stretch max-md:py-3')}>
          {waiting ? (
            <>
              <span className="min-w-0 flex-1 font-mono text-[11.5px] text-fg-3 md:truncate">{t('approval.rule', { rule: approval.rule, when: until(approval.expires_at) })}</span>
              {!approval.can_decide ? <span className="text-[12px] text-fg-3">{t('approval.waitManager')}</span> : phone ? <DecideButtons a={approval} wide /> : <DecideButtons a={approval} />}
            </>
          ) : (
            <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-fg-3">
              {approval.rule} · {approval.status === 'pending' ? t('approval.needs') : decisionLabel(approval)}
              {approval.note ? ` · ${approval.note}` : ''}
            </span>
          )}
        </div>
      )}
    </div>
  )
}

/** The tool calls a script made, one line each. */
function ScriptCalls({ calls, done }: { calls: ScriptCall[]; done: boolean }) {
  return (
    <div className="flex max-h-[200px] flex-col gap-1 overflow-y-auto border-y border-line py-2 text-[12px]">
      {calls.map((c) => (
        <div key={c.id} className="flex items-center gap-2">
          <span className="shrink-0">
            {c.duration_ms == null ? <Hourglass size={12} className={cx('text-fg-3', !done && 'animate-pulse')} /> : c.is_error ? <X size={12} className="text-err" /> : <Check size={12} className="text-ok" />}
          </span>
          <span className="shrink-0 text-fg-2">{c.name}</span>
          <span className="min-w-0 flex-1 truncate text-fg-3" title={c.about}>{c.about}</span>
          {c.duration_ms != null && <span className="shrink-0 text-fg-3">{duration(c.duration_ms)}</span>}
        </div>
      ))}
    </div>
  )
}

/** A message sent while the run is going, waiting for the next step. */
function Queued({ item, sessionId }: { item: SteerItem; sessionId: string }) {
  const interrupt = useMutation({ mutationFn: () => post(`/api/sessions/${sessionId}/interrupt`) })
  const text = item.content.filter((b) => b.type === 'text').map((b) => (b as { text: string }).text).join('\n')
  const images = item.content.filter((b) => b.type === 'image').length
  const files = item.content.filter((b) => b.type === 'file').length
  const now = item.interrupt || interrupt.isPending || interrupt.isSuccess
  return (
    <div className="flex flex-col items-end gap-1.5">
      <div className="max-w-[80%] rounded-[8px] border border-line-strong px-4 py-2.5 text-[14px] leading-relaxed whitespace-pre-wrap text-fg-2">
        {text}
        {images > 0 && (
          <span className="ml-2 inline-flex items-center gap-1 font-mono text-[11px] text-fg-3">
            <ImageIcon size={12} /> {images}
          </span>
        )}
        {files > 0 && (
          <span className="ml-2 inline-flex items-center gap-1 font-mono text-[11px] text-fg-3">
            <Paperclip size={12} /> {files}
          </span>
        )}
      </div>
      <span className="flex items-center gap-2 font-mono text-[11px] text-fg-3">
        <Hourglass size={12} />
        {now ? t('chat.interrupting') : t('chat.queuedNext')}
        {!now && (
          <>
            <span>·</span>
            <button type="button" onClick={() => interrupt.mutate()} className="cursor-pointer font-sans text-[12px] text-fg-2 hover:text-fg">
              {t('chat.interruptNow')}
            </button>
          </>
        )}
      </span>
    </div>
  )
}

/** A file being uploaded for the next message, or uploaded and waiting to be sent. */
type Pending = { key: number; name: string; type: string; size: number; progress: number; id?: string; error?: string; abort?: () => void }

const MAX_FILES = 10
// Pictures go to the model as images; every other file is placed on the agent's computer.
const VISION = ['image/png', 'image/jpeg', 'image/gif', 'image/webp']
let pendingKey = 0

/** Commands the message box runs instead of sending them. */
const COMMANDS = [{ name: '/new', hint: 'chat.cmd.new' }] as const

function Composer({ sessionId, agentId, agentName, busy, queued, onStop, stopping, reply, onReplyDone, onSent, starter }: { sessionId: string; agentId?: string; agentName: string; busy: boolean; queued: number; onStop: () => void; stopping: boolean; reply: Quoted | null; onReplyDone: () => void; onSent: () => void; starter: { text: string } | null }) {
  const qc = useQueryClient()
  const nav = useNavigate()
  const { org } = useOrg()
  const [text, setText] = useState('')
  const ta = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    if (reply) ta.current?.focus()
  }, [reply])
  // A suggestion fills the box; the person sends it, or changes it first.
  useEffect(() => {
    if (!starter) return
    setText(starter.text)
    ta.current?.focus()
  }, [starter])
  // "/", "/n", … offer the commands they start.
  const typed = text.trim()
  const commands = /^\/[a-z]*$/.test(typed) ? COMMANDS.filter((c) => c.name.startsWith(typed)) : []
  const dictation = useDictation(org.id, (said) => setText((cur) => joinText(cur, said)))
  const [images, setImages] = useState<{ media_type: string; data: string; name: string }[]>([])
  const [files, setFiles] = useState<Pending[]>([])
  const [problem, setProblem] = useState<string>()
  const [dragging, setDragging] = useState(false)
  const fileRef = useRef<HTMLInputElement>(null)
  const uploading = files.some((f) => !f.id && !f.error)
  // The server's limit (Admin › Settings › Files); it checks again on upload.
  const maxFile = useFileLimits().data?.max_attachment_bytes ?? 500 << 20
  const send = useMutation({
    mutationFn: ({ interrupt, command }: { interrupt: boolean; command?: string }) =>
      post<{ status: string; session?: string }>(`/api/sessions/${sessionId}/messages`, {
        text: command ?? text,
        images: command ? [] : images.map(({ media_type, data, name }) => ({ media_type, data, name })),
        attachments: command ? [] : files.filter((f) => f.id).map((f) => f.id),
        interrupt,
        reply_to: command ? undefined : reply?.id,
        // The language the agent greets in after /new: the app's, not the browser's.
        lang: locale(),
      }),
    onSuccess: async (r, v) => {
      setText('')
      setProblem(undefined)
      onSent()
      if (!v.command) {
        setImages([])
        setFiles([])
        onReplyDone()
      }
      qc.invalidateQueries({ queryKey: ['sessions-org'] })
      if (r.status === 'new' && r.session && r.session !== sessionId) {
        // The conversation goes on in the new session; the list has to know it first.
        await qc.resetQueries({ queryKey: ['thread', agentId] })
        nav(`/chat/${r.session}`)
      }
    },
  })
  const ready = files.filter((f) => f.id).length
  const runCommand = (name: string) => !send.isPending && send.mutate({ interrupt: false, command: name })
  const canSend = (text.trim() || images.length || ready) && !uploading && !send.isPending
  // While the agent works, the send button stops it until something is written.
  const stopMode = busy && !text.trim() && !images.length && !files.length
  const patchFile = (key: number, p: Partial<Pending>) => setFiles((fs) => fs.map((f) => (f.key === key ? { ...f, ...p } : f)))

  async function addFiles(list: FileList | File[] | null) {
    setProblem(undefined)
    let count = files.length
    for (const f of Array.from(list ?? [])) {
      if (VISION.includes(f.type) && f.size <= 5 << 20) {
        const data = await new Promise<string>((res) => {
          const r = new FileReader()
          r.onload = () => res(String(r.result).split(',')[1])
          r.readAsDataURL(f)
        })
        setImages((i) => [...i, { media_type: f.type, data, name: f.name }])
        continue
      }
      if (count >= MAX_FILES) {
        setProblem(t('chat.tooManyFiles', { n: MAX_FILES }))
        break
      }
      if (f.size > maxFile) {
        setProblem(t('chat.fileTooLarge', { name: f.name, max: fileSize(maxFile) }))
        continue
      }
      count++
      const key = ++pendingKey
      const up = uploadAttachment(sessionId, f, (p) => patchFile(key, { progress: p }))
      setFiles((fs) => [...fs, { key, name: f.name, type: f.type, size: f.size, progress: 0, abort: up.abort }])
      up.done.then(
        (r) => patchFile(key, { id: r.id, progress: 1, abort: undefined }),
        (e: Error) => e.message !== 'aborted' && patchFile(key, { error: e.message, abort: undefined }),
      )
    }
  }
  function remove(f: Pending) {
    f.abort?.()
    setFiles((fs) => fs.filter((x) => x.key !== f.key))
  }

  // Files dropped anywhere on the page attach to the next message.
  const add = useRef(addFiles)
  add.current = addFiles
  useEffect(() => {
    setChatBox({
      addFiles: (f) => void add.current(f),
      addText: (more) => {
        setText((cur) => (cur.trim() ? `${cur.trimEnd()}\n\n${more}` : more))
        ta.current?.focus()
      },
    })
    return () => setChatBox(null)
  }, [])
  const Above = getRemote()?.AboveComposer
  useEffect(() => {
    let depth = 0
    const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes('Files')
    const enter = (e: DragEvent) => {
      if (!hasFiles(e)) return
      depth++
      setDragging(true)
    }
    const leave = (e: DragEvent) => {
      if (!hasFiles(e)) return
      depth = Math.max(0, depth - 1)
      if (!depth) setDragging(false)
    }
    const over = (e: DragEvent) => hasFiles(e) && e.preventDefault()
    const drop = (e: DragEvent) => {
      if (!hasFiles(e)) return
      e.preventDefault()
      depth = 0
      setDragging(false)
      add.current(e.dataTransfer?.files ?? null)
    }
    window.addEventListener('dragenter', enter)
    window.addEventListener('dragleave', leave)
    window.addEventListener('dragover', over)
    window.addEventListener('drop', drop)
    return () => {
      window.removeEventListener('dragenter', enter)
      window.removeEventListener('dragleave', leave)
      window.removeEventListener('dragover', over)
      window.removeEventListener('drop', drop)
    }
  }, [])

  const chip = 'flex h-[26px] items-center gap-1.5 rounded border border-line-strong px-2 font-mono text-[11.5px] text-fg-2'
  return (
    <div className="px-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] md:px-6 md:pb-4">
      {commands.length > 0 && (
        <div className="mx-auto mb-2 max-w-[760px] rounded-ui border border-line-strong bg-surface p-1 shadow-xl" role="listbox">
          <p className="label-caps px-2.5 pt-1.5 pb-1 !text-[10.5px]">{t('chat.commands')}</p>
          {commands.map((c) => (
            <button key={c.name} type="button" role="option" aria-selected onMouseDown={(e) => (e.preventDefault(), runCommand(c.name))} className="flex w-full cursor-pointer items-start gap-3 rounded-[4px] bg-raised px-2.5 py-2 text-left">
              <span className="w-12 shrink-0 font-mono text-[12.5px] text-fg">{c.name}</span>
              <span className="text-[12.5px] leading-snug text-fg-2">{t(c.hint)}</span>
            </button>
          ))}
          <p className="px-2.5 pt-1 pb-1.5 font-mono text-[10.5px] text-fg-3">{t('chat.cmdHint')}</p>
        </div>
      )}
      {Above && <Above />}
      <div className={cx('mx-auto max-w-[760px]', messageBox, dragging && 'border-dashed !border-fg-2')}>
        {reply && (
          <div className="mx-3 mt-3 flex items-center gap-2.5 rounded-[4px] border-l-2 border-line-strong bg-raised px-2.5 py-1.5">
            <Reply size={14} className="shrink-0 text-fg-2" />
            <button type="button" className="min-w-0 flex-1 cursor-pointer text-left" onClick={() => showMessage(reply.id)}>
              <span className="block truncate text-[12px] font-semibold text-fg-2">{t('chat.replyingTo', { name: reply.who })}</span>
              <span className="block truncate text-[12px] text-fg-3">{reply.text}</span>
            </button>
            <button type="button" title={t('common.cancel')} aria-label={t('common.cancel')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={onReplyDone}>
              <X size={14} />
            </button>
          </div>
        )}
        {(images.length > 0 || files.length > 0) && (
          <div className="flex flex-wrap gap-2 px-3 pt-3">
            {images.map((i, k) => (
              <span key={`i${k}`} className={chip}>
                <ImageIcon size={13} /> <span className="max-w-[200px] truncate text-fg">{i.name}</span>
                <button type="button" aria-label={t('chat.removeFile', { name: i.name })} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => setImages(images.filter((_, j) => j !== k))}>
                  <X size={12} />
                </button>
              </span>
            ))}
            {files.map((f) => (
              <span key={f.key} className={cx(chip, f.error && 'border-err/60')} title={f.error}>
                {f.error ? <TriangleAlert size={13} className="text-err" /> : fileIcon(f.name, f.type, 13)}
                <span className="max-w-[200px] truncate text-fg">{f.name}</span>
                <span className={f.id || f.error ? 'text-fg-3' : 'text-fg-2'}>{f.error ? '' : f.id ? fileSize(f.size) : `${Math.round(f.progress * 100)}%`}</span>
                <button type="button" aria-label={t('chat.removeFile', { name: f.name })} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => remove(f)}>
                  <X size={12} />
                </button>
              </span>
            ))}
          </div>
        )}
        <MessageText
          box={ta}
          value={text}
          aria-label={t('chat.message', { name: agentName })}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => {
            if (e.clipboardData.files.length) {
              e.preventDefault()
              addFiles(e.clipboardData.files)
            }
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && reply) onReplyDone()
            if (e.key === 'Tab' && commands.length && typed !== commands[0].name) {
              e.preventDefault()
              setText(commands[0].name)
            }
            if (sends(e)) {
              e.preventDefault()
              if (commands.length && !images.length && !files.length) runCommand(commands[0].name)
              // While the agent works, Enter queues for its next step; Ctrl/⌘+Enter interrupts.
              else if (canSend) send.mutate({ interrupt: busy && (e.metaKey || e.ctrlKey) })
            }
          }}
          placeholder={dragging ? t('chat.dropFiles') : busy ? t('chat.steerPlaceholder', { name: agentName }) : t('chat.message', { name: agentName })}
          className="px-4 pt-3.5"
        />
        <DictationStatus d={dictation} />
        <div className="flex items-center gap-0.5 p-1.5">
          <button type="button" className={roundTool} title={t('chat.attach')} aria-label={t('chat.attach')} onClick={() => fileRef.current?.click()}>
            <Paperclip size={17} aria-hidden />
          </button>
          <MicButton d={dictation} />
          <input
            ref={fileRef}
            type="file"
            multiple
            hidden
            onChange={(e) => {
              addFiles(e.target.files)
              e.target.value = ''
            }}
          />
          {stopMode ? (
            <StopButton label={t('vm.stop')} disabled={stopping} onClick={onStop} />
          ) : (
            <SendButton label={t('chat.send')} title={uploading ? t('chat.uploading') : busy ? t('chat.queueTitle') : undefined} disabled={!canSend} onClick={() => (commands.length && !images.length && !files.length ? runCommand(commands[0].name) : send.mutate({ interrupt: false }))} />
          )}
        </div>
      </div>
      {(busy || queued > 0) && (
        <div className="mx-auto mt-1.5 flex max-w-[760px] justify-between px-0.5 font-mono text-[11px] text-fg-3">
          <span className="pointer-coarse:hidden">{busy ? t('chat.steerHint') : ''}</span>
          {queued > 0 && <span>{t('chat.queuedCount', { n: queued })}</span>}
        </div>
      )}
      {(send.error || problem || dictation.error) && (
        <div className="mx-auto mt-2 max-w-[760px]">
          <ErrorText error={send.error ?? problem ?? dictation.error} />
        </div>
      )}
    </div>
  )
}

function RunContext({ detail, context, status, usedVms, toolCount, plan, subagents }: { detail?: SessionDetail; context: ContextBreakdownData | null; status: string; usedVms: string[]; toolCount: number; plan: Plan | null; subagents: Record<string, SubagentRun> }) {
  // A plan shows while it has steps left; once every step is done it leaves the panel.
  const planOpen = !!plan && plan.steps.some((s) => s.status !== 'done')
  const [now, setNow] = useState(Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [])
  const elapsed = detail ? Math.max(0, now - new Date(detail.created_at).getTime()) : 0
  const row = (k: string, v: React.ReactNode) => (
    <div className="flex items-center justify-between gap-3 py-2 text-[13px]">
      <span className="text-fg-2">{k}</span>
      <span className="font-mono text-[12.5px]">{v}</span>
    </div>
  )
  return (
    <div className="flex flex-col gap-4">
      {planOpen && <PlanCard plan={plan} subagents={subagents} />}
      <div className="divide-y divide-line/0">
        {row(t('col.status'), <span className="flex items-center gap-1.5"><Dot status={status === 'running' || status === 'queued' ? 'active' : status} />{tr('status', status)}</span>)}
        <div className="flex items-start justify-between gap-3 py-2 text-[13px]">
          <span className="text-fg-2">{t('chat.vmsUsed')}</span>
          <span className="flex flex-wrap justify-end gap-1">{usedVms.length ? usedVms.map((v) => <Tag key={v}>{v}</Tag>) : <span className="font-mono text-[12.5px] text-fg-3">—</span>}</span>
        </div>
        {row(t('chat.toolCalls'), toolCount)}
        {row(t('col.tokens'), detail ? t('chat.tokensInOut', { in: compact(detail.input_tokens), out: compact(detail.output_tokens) }) : '—')}
        {detail && detail.input_tokens > 0 && row(t('chat.cache'), t('chat.cacheRead', { pct: Math.round((detail.cache_read_tokens / detail.input_tokens) * 100) }))}
        {row(t('chat.elapsed'), detail ? duration(elapsed) : '—')}
        {row(t('col.trigger'), detail ? tr('trigger', detail.kind) : '—')}
      </div>
      {context && <ContextBreakdown context={context} />}
    </div>
  )
}

const STEP_ICON: Record<PlanStatus, ReactNode> = {
  done: <CircleCheck size={14} className="text-ok" />,
  in_progress: <LoaderCircle size={14} className="animate-spin text-run" />,
  pending: <Circle size={14} className="text-line-strong" />,
  blocked: <CircleAlert size={14} className="text-warn" />,
}

/** The goal and steps the agent set with update_plan, with the subagents working on them. */
function PlanCard({ plan, subagents }: { plan: Plan; subagents: Record<string, SubagentRun> }) {
  const done = plan.steps.filter((s) => s.status === 'done').length
  return (
    <div className="flex flex-col gap-3 rounded-ui border border-line p-3">
      <div className="flex items-center justify-between">
        <span className="label-caps">{t('chat.plan')}</span>
        <span className="font-mono text-[11.5px] text-fg-2">
          {done} / {plan.steps.length}
        </span>
      </div>
      <p className="text-[13px] leading-snug font-medium">{plan.goal}</p>
      <div className="h-1 overflow-hidden rounded-full bg-line">
        <div className="h-full rounded-full bg-ok transition-[width] duration-500" style={{ width: `${(done / plan.steps.length) * 100}%` }} />
      </div>
      <ol className="flex flex-col gap-2">
        {plan.steps.map((s, i) => {
          const sub = s.call ? subagents[s.call] : undefined
          return (
            <li key={i} className="flex items-start gap-2 text-[12.5px]">
              <span className="mt-[1.5px] shrink-0" title={tr('planStatus', s.status)}>
                {STEP_ICON[s.status] ?? STEP_ICON.pending}
              </span>
              <span className={cx('min-w-0 flex-1 leading-snug', s.status === 'done' ? 'text-fg-3' : 'text-fg')}>
                {s.title}
                {s.note && <span className={cx('block text-[11.5px]', s.status === 'blocked' ? 'text-warn' : 'text-fg-3')}>{s.note}</span>}
              </span>
              {sub && (
                <Link to={`/chat/${sub.id}`} title={t('chat.openSession')} className="flex shrink-0 items-center gap-0.5 rounded-[4px] border border-line-strong px-1.5 font-mono text-[11px] text-fg-2 hover:text-fg">
                  {t('chat.planSubagent')}
                  <ArrowUpRight size={11} />
                </Link>
              )}
            </li>
          )
        })}
      </ol>
    </div>
  )
}
