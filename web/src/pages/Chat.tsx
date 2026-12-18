import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUp, ArrowUpRight, Brain, Circle, CircleAlert, CircleCheck, LoaderCircle, MessagesSquare, Copy, Download, GitBranch, GitFork, Hand, Hourglass, KeyRound, Layers, Check, History, ChevronDown, ChevronRight, ChevronUp, FileArchive, FileSpreadsheet, FileText, Globe, Image as ImageIcon, LayoutDashboard, Monitor, Paperclip, Plug, Server, SquarePen, SquareTerminal, Square, TriangleAlert, X, Wrench } from 'lucide-react'
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, fileSize, post, uploadAttachment, wsUrl, type Agent, type ArtifactInfo, type Block, type Approval, type ChatMessage, type Compaction, type SessionDetail, type SessionListItem, type Plan, type PlanStatus, type SteerItem, type SubagentRun, type ToolResultPart } from '../api'
import { ArtifactCard, ArtifactView } from '../components/Artifact'
import { AgentCharacter } from '../components/Character'
import { DictationStatus, MicButton, joinText, useDictation } from '../components/Dictation'
import { Markdown } from '../components/LazyMarkdown'
import { HumanRequest, isHumanRequest, requestOutcome } from '../components/HumanRequest'
import { TerminalView } from '../components/TerminalView'
import { Button, Dot, Empty, ErrorText, SearchBox, Segmented, Tag, cx } from '../components/ui'
import { VncView } from '../components/VncView'
import { useOrg } from '../ctx'
import { clock, compact, duration, until } from '../format'
import { toolSummary as summary } from '../toolSummary'
import { DecideButtons, decisionLabel } from './Approvals'
import { ListRow, NewChat, RoomAvatar, RoomView, roomPreview } from './ChatRooms'
import { useRooms, type Room } from '../rooms'
import { useFileLimits } from './SystemFiles'
import { t, tr } from '../i18n'
import { WidgetCard, widgetId } from '../components/widget/ChatCard'

export default function Chat() {
  const { sessionId, roomId } = useParams()
  const { org, me } = useOrg()
  const nav = useNavigate()
  const [params] = useSearchParams()
  // An open artifact needs the room: the list steps aside unless the screen is wide.
  const artifactOpen = !!sessionId && params.has('artifact')
  const [q, setQ] = useState('')
  const [picking, setPicking] = useState(false)
  const list = useQuery({ queryKey: ['sessions-org', org.id, 'per-agent'], queryFn: () => api<SessionListItem[]>(`/api/orgs/${org.id}/sessions?per_agent=true`), refetchInterval: 5000 })
  const rooms = useRooms()
  // The open session may be an earlier one with its agent: its agent's row stays selected.
  const open = useQuery({ queryKey: ['session', sessionId], queryFn: () => api<SessionDetail>(`/api/sessions/${sessionId}`), enabled: !!sessionId })
  const openAgent = open.data?.agent.id
  const ql = q.toLowerCase()
  const agents = (list.data ?? []).filter((s) => (s.agent + s.title).toLowerCase().includes(ql))
  const matches = (r: Room) => (r.title + r.members.map((m) => m.name).join(' ') + r.agents.map((a) => a.name).join(' ')).toLowerCase().includes(ql)
  const teams = (rooms.data ?? []).filter((r) => r.kind === 'team' && matches(r))
  const direct = (rooms.data ?? []).filter((r) => r.kind !== 'team' && (r.last || r.id === roomId) && matches(r))
  const nothing = list.data && rooms.data && agents.length + teams.length + direct.length === 0

  return (
    <div className="flex h-full">
      <div className={cx('flex w-[250px] shrink-0 flex-col border-r border-line', artifactOpen && 'max-[1599px]:hidden')}>
        <div className="flex items-center justify-between px-4 pt-6 pb-3">
          <h2 className="text-[17px] font-semibold">{t('nav.chat')}</h2>
          <button title={t('rooms.newTitle')} className="cursor-pointer text-fg-2 hover:text-fg" onClick={() => setPicking(true)}>
            <SquarePen size={17} />
          </button>
        </div>
        <SearchBox value={q} onChange={setQ} placeholder={t('common.search')} className="mx-4 mb-3" />
        <div className="flex-1 overflow-y-auto border-t border-line">
          {nothing && <p className="px-4 py-6 text-[13px] text-fg-3">{q ? t('common.tryOtherSearch') : t('chat.none')}</p>}
          {agents.length > 0 && <Section label={t('rooms.agents')} />}
          {agents.map((s) => (
            <ListRow
              key={s.id}
              active={!!sessionId && (s.id === sessionId || s.agent_id === openAgent)}
              onClick={() => nav(`/chat/${s.id}`)}
              avatar={<AgentCharacter id={s.agent_id} working={s.status === 'running'} />}
              title={s.agent}
              time={clock(s.updated_at)}
              dot={<Dot status={s.status === 'running' || s.status === 'queued' ? 'active' : s.status} />}
              sub={s.title || t('chat.new')}
            />
          ))}
          {teams.length > 0 && <Section label={t('rooms.teams')} />}
          {teams.map((r) => (
            <ListRow key={r.id} active={r.id === roomId} onClick={() => nav(`/chat/room/${r.id}`)} avatar={<RoomAvatar room={r} />} title={r.title} time={r.last ? clock(r.last.created_at) : ''} sub={roomPreview(r, me.id)} unread={r.id === roomId ? 0 : r.unread} />
          ))}
          {direct.length > 0 && <Section label={t('rooms.direct')} />}
          {direct.map((r) => (
            <ListRow key={r.id} active={r.id === roomId} onClick={() => nav(`/chat/room/${r.id}`)} avatar={<RoomAvatar room={r} />} title={r.title} time={r.last ? clock(r.last.created_at) : ''} sub={roomPreview(r, me.id)} unread={r.id === roomId ? 0 : r.unread} />
          ))}
        </div>
      </div>
      {roomId ? (
        <RoomView key={roomId} id={roomId} />
      ) : sessionId ? (
        <Conversation key={sessionId} id={sessionId} />
      ) : (
        <div className="flex flex-1 items-center justify-center">
          <Empty title={t('chat.pick')}>
            <Button className="mt-3" variant="primary" onClick={() => setPicking(true)}>
              {t('rooms.newTitle')}
            </Button>
          </Empty>
        </div>
      )}
      {picking && <NewChat sessions={list.data ?? []} onClose={() => setPicking(false)} />}
    </div>
  )
}

function Section({ label }: { label: string }) {
  return <p className="label-caps border-b border-line px-4 pt-3 pb-1.5 !text-[10.5px]">{label}</p>
}

/** Earlier conversations with the agent, and a fresh one. */
function AgentHistory({ agentId, current }: { agentId: string; current: string }) {
  const { org } = useOrg()
  const nav = useNavigate()
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const past = useQuery({ queryKey: ['sessions-org', org.id, 'agent', agentId], queryFn: () => api<SessionListItem[]>(`/api/orgs/${org.id}/sessions?agent=${agentId}&limit=30`), enabled: open })
  const fresh = useMutation({
    mutationFn: () => post<{ id: string }>(`/api/agents/${agentId}/sessions`),
    onSuccess: (s) => nav(`/chat/${s.id}`),
  })
  useEffect(() => {
    if (!open) return
    const close = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setOpen(false)
    document.addEventListener('mousedown', close)
    return () => document.removeEventListener('mousedown', close)
  }, [open])
  return (
    <div ref={box} className="relative flex items-center gap-2">
      <Button icon={<History size={14} />} onClick={() => setOpen(!open)}>
        {t('chat.history')}
      </Button>
      <Button icon={<SquarePen size={14} />} disabled={fresh.isPending} onClick={() => fresh.mutate()} title={t('chat.newWithAgent')}>
        {t('chat.newShort')}
      </Button>
      {open && (
        <div className="absolute top-[42px] right-0 z-30 w-[320px] rounded-ui border border-line-strong bg-surface p-1 shadow-xl">
          <p className="label-caps px-3 pt-2 pb-1 !text-[10.5px]">{t('chat.earlier')}</p>
          <div className="max-h-[360px] overflow-y-auto">
            {past.data?.length === 0 && <p className="px-3 py-2 text-[13px] text-fg-3">{t('chat.noEarlier')}</p>}
            {past.data?.map((s) => (
              <button key={s.id} onClick={() => (setOpen(false), nav(`/chat/${s.id}`))} className={cx('flex w-full cursor-pointer items-center gap-3 rounded-[4px] px-3 py-1.5 text-left', s.id === current ? 'bg-raised' : 'hover:bg-raised')}>
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13px]">{s.title || t('chat.new')}</span>
                  <span className="block truncate font-mono text-[11px] text-fg-3">
                    {clock(s.updated_at)} · {tr('trigger', s.kind)}
                    {!s.mine && s.created_by ? ` · ${s.created_by}` : ''}
                  </span>
                </span>
                {s.id === current && <Check size={14} />}
              </button>
            ))}
          </div>
        </div>
      )}
      <ErrorText error={fresh.error} />
    </div>
  )
}

interface LiveTool {
  name: string
  input?: Record<string, unknown>
  vm?: string | null
  result?: { text: string; images: { media_type: string; data: string }[]; files?: SentPart[]; is_error: boolean; duration_ms: number }
}

function Conversation({ id }: { id: string }) {
  const qc = useQueryClient()
  const s = useQuery({ queryKey: ['session', id], queryFn: () => api<SessionDetail>(`/api/sessions/${id}`) })
  const agent = useQuery({ queryKey: ['agent', s.data?.agent.id], queryFn: () => api<Agent>(`/api/agents/${s.data!.agent.id}`), enabled: !!s.data })
  const [messages, setMessages] = useState<ChatMessage[]>([])
  const [status, setStatus] = useState('idle')
  const [streaming, setStreaming] = useState('')
  const [thinking, setThinking] = useState('')
  const [live, setLive] = useState<Record<string, LiveTool>>({})
  const [error, setError] = useState<string | null>(null)
  const [compactions, setCompactions] = useState<Compaction[]>([])
  const [compacting, setCompacting] = useState(false)
  const [fallback, setFallback] = useState<string | null>(null)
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

  useEffect(() => {
    if (!s.data) return
    setMessages(s.data.messages)
    setCompactions(s.data.compactions ?? [])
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
      ws = new WebSocket(wsUrl(`/api/sessions/${id}/events`))
      ws.onmessage = (e) => {
        const ev = JSON.parse(e.data)
        switch (ev.type) {
          case 'status':
            setStatus(ev.status)
            if (ev.status === 'running' || ev.status === 'queued') setError(null)
            break
          case 'text_delta':
            setStreaming((t) => t + ev.text)
            break
          case 'thinking_delta':
            setThinking((t) => t + ev.text)
            break
          case 'message':
            setMessages((m) => (m.some((x) => x.id === ev.message.id) ? m : [...m, ev.message]))
            if (ev.message.role === 'assistant') {
              setStreaming('')
              setThinking('')
            }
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
          case 'plan':
            setPlan(ev.plan)
            break
          case 'artifact':
            // The agent made or changed one: open it at its latest version.
            qc.invalidateQueries({ queryKey: ['session-artifacts', id] })
            qc.invalidateQueries({ queryKey: ['artifact', ev.artifact.id] })
            qc.invalidateQueries({ queryKey: ['artifacts'] })
            show.current(ev.artifact.id)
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
            setStreaming('')
            setThinking('')
            setLive((l) => Object.fromEntries(Object.entries(l).filter(([, v]) => v.input || v.result)))
            break
          case 'model_fallback':
            setFallback(ev.to)
            break
          case 'compacting':
            setCompacting(true)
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
            setStreaming('')
            setThinking('')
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
  }, [id, qc])

  useEffect(() => {
    const el = scroller.current
    if (el && stick.current) el.scrollTop = el.scrollHeight
  }, [messages, streaming, thinking, live])

  const results = useMemo(() => {
    const m: Record<string, Extract<Block, { type: 'tool_result' }>> = {}
    for (const msg of messages) for (const b of msg.content) if (b.type === 'tool_result') m[b.tool_use_id] = b
    return m
  }, [messages])

  const durations = useMemo(() => Object.fromEntries((s.data?.tool_calls ?? []).map((c) => [c.id, c.duration_ms ?? 0])), [s.data])
  const busy = status === 'running' || status === 'queued'
  const cancel = useMutation({ mutationFn: () => post(`/api/sessions/${id}/cancel`) })
  const d = s.data
  const a = agent.data
  // Sessions nobody writes in from here: a subagent's, a channel's, a chat room's, or one with another agent.
  const elsewhere = !!(d?.parent || d?.channel || d?.room || d?.peer)
  const vmCalls = Object.values(live).map((t) => t.vm).filter(Boolean) as string[]
  const usedVms = [...new Set(vmCalls)]
  const lastVm = vmCalls[vmCalls.length - 1]

  if (s.error) return <div className="flex-1 p-8"><ErrorText error={s.error} /></div>

  return (
    <>
      <div className="flex min-w-0 flex-1 flex-col border-r border-line">
        <div className="flex h-[60px] shrink-0 items-center justify-between border-b border-line px-6">
          <div className="flex min-w-0 items-center gap-3">
            {d && <AgentCharacter id={d.agent.id} size={34} working={busy} />}
            <div className="min-w-0">
              <div className="flex items-center gap-2 text-[15px] font-semibold">
                <Dot status={busy ? 'active' : status} />
                {d?.agent.name}
              </div>
              <div className="truncate font-mono text-[11.5px] text-fg-3">
                {d?.agent.model}
                {d?.title ? ` · ${d.title}` : ''}
              </div>
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {d && !d.parent && <AgentHistory agentId={d.agent.id} current={id} />}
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
          className="flex-1 overflow-y-auto px-6 py-6"
        >
          <div className="mx-auto flex max-w-[760px] flex-col gap-4">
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
            {d?.forked_from && <ForkBanner from={d.forked_from} at={d.created_at} />}
            {messages.length === 0 && d && (
              <div className="flex flex-col items-center gap-4 py-10">
                <AgentCharacter id={d.agent.id} size={112} />
                <p className="text-center text-[14px] text-fg-3">{t('chat.sendToStart', { name: d.agent.name })}</p>
              </div>
            )}
            <Transcript
              sessionId={id}
              messages={messages}
              compactions={compactions}
              streaming={streaming}
              thinking={thinking}
              live={live}
              busy={busy}
              actions={!elsewhere || !!d?.channel}
              ctx={{ results, live, approvals, children, messaged, durations, artifacts, openArtifact, onArtifact: showArtifact }}
              working={busy && !streaming && <p className="animate-pulse font-mono text-[12px] text-fg-3">{compacting ? t('chat.compacting') : status === 'queued' ? t('chat.queued') : t('chat.working')}</p>}
            />
            {inbox.map((q) => (
              <Queued key={q.id} item={q} sessionId={id} />
            ))}
            {status === 'waiting' && <p className="font-mono text-[12px] text-warn">{(d?.approvals ?? []).some((a) => a.status === 'pending' && isHumanRequest(a)) ? t('chat.waitingPerson') : t('chat.waiting')}</p>}
            {fallback && busy && <p className="font-mono text-[12px] text-warn">{t('chat.fallback', { model: fallback })}</p>}
            {error && !busy && <ErrorText error={error} />}
          </div>
        </div>
        {d?.parent ? (
          <p className="border-t border-line px-6 py-4 text-center text-[12.5px] text-fg-3">{t('chat.subagentNoReply')}</p>
        ) : d?.room ? (
          <p className="border-t border-line px-6 py-4 text-center text-[12.5px] text-fg-3">{t('chat.roomNoReply', { agent: d.agent.name })}</p>
        ) : d?.peer ? (
          <p className="border-t border-line px-6 py-4 text-center text-[12.5px] text-fg-3">{t('chat.peerNoReply', { peer: d.peer.name })}</p>
        ) : d?.channel ? (
          <p className="border-t border-line px-6 py-4 text-center text-[12.5px] text-fg-3">{t('chat.channelNoReply', { kind: d.channel.service ?? (d.channel.kind === 'slack' ? 'Slack' : 'Telegram'), name: d.channel.name })}</p>
        ) : (
          <Composer sessionId={id} agentName={d?.agent.name ?? ''} busy={busy} queued={inbox.length} onStop={() => cancel.mutate()} stopping={cancel.isPending} />
        )}
      </div>
      {openArtifact ? (
        <ArtifactView key={openArtifact} id={openArtifact} version={openVersion} onVersion={(v) => showArtifact(openArtifact, v)} onClose={() => showArtifact(null)} className="w-[52%] max-w-[1100px] min-w-[420px] shrink-0" />
      ) : (
        <RunContext detail={d} agent={a} status={status} usedVms={usedVms} lastVm={lastVm} toolCount={Object.keys(live).length} plan={plan} subagents={children} />
      )}
    </>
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

function TurnActions({ sessionId, messages, index }: { sessionId: string; messages: ChatMessage[]; index: number }) {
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
    <div className="-mt-1 flex items-center gap-3 text-[12px] text-fg-3">
      {text && (
        <button
          type="button"
          className="flex cursor-pointer items-center gap-1.5 hover:text-fg"
          onClick={() => navigator.clipboard?.writeText(text).then(() => (setCopied(true), setTimeout(() => setCopied(false), 1500)))}
        >
          {copied ? <Check size={13} /> : <Copy size={13} />} {copied ? t('common.copied') : t('common.copy')}
        </button>
      )}
      <button type="button" title={t('chat.forkHint')} disabled={fork.isPending} className="flex cursor-pointer items-center gap-1.5 hover:text-fg disabled:opacity-50" onClick={() => fork.mutate()}>
        <GitBranch size={13} /> {t('chat.fork')}
      </button>
      {fork.error && <ErrorText error={fork.error} />}
    </div>
  )
}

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

function UserMessage({ m }: { m: ChatMessage }) {
  const texts = m.content.filter((b) => b.type === 'text') as { text: string }[]
  const imgs = m.content.filter((b) => b.type === 'image') as { media_type: string; data: string }[]
  const files = m.content.filter((b) => b.type === 'file') as FileBlock[]
  if (!texts.length && !imgs.length && !files.length) return null
  return (
    <div className="flex justify-end">
      <div className="max-w-[80%] rounded-[8px] bg-ink px-4 py-2.5 text-[14px] leading-relaxed whitespace-pre-wrap text-on-ink">
        {imgs.map((i, k) => (
          <img key={k} src={`data:${i.media_type};base64,${i.data}`} className="mb-2 max-h-48 rounded" />
        ))}
        {files.length > 0 && (
          <div className={cx('flex min-w-[260px] flex-col gap-1.5', texts.length > 0 && 'mb-2')}>
            {files.map((f) => (
              <FileChip key={f.id} file={f} />
            ))}
          </div>
        )}
        {texts
          .map((t) => t.text)
          .join('\n')
          // A subagent's instructions: show the task, not the framing around it.
          .replace(/^[\s\S]*?<task>\n([\s\S]*?)\n<\/task>\s*$/, '$1')}
      </div>
    </div>
  )
}

type ToolUse = Extract<Block, { type: 'tool_use' }>
interface Ctx {
  results: Record<string, Extract<Block, { type: 'tool_result' }>>
  live: Record<string, LiveTool>
  approvals: Record<string, Approval>
  children: Record<string, SubagentRun>
  messaged: Record<string, { session: string; agent: string }>
  durations: Record<string, number>
  /** The session's artifacts by the agent's name for them. */
  artifacts: Record<string, ArtifactInfo>
  openArtifact: string | null
  onArtifact: (id: string, version?: number | null) => void
}
/** One step of the agent's work: folded together with its neighbours, like Claude does. */
type Step = { key: string; kind: 'thinking'; text: string } | { key: string; kind: 'tool'; tool: ToolUse; live?: LiveTool }
type Item =
  | { key: string; kind: 'step'; step: Step }
  | { key: string; kind: 'text'; text: string }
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

/**
 * The conversation, with the agent's thinking and tool calls folded into one line per run
 * of steps (text between two steps goes inside; the answer after the last one stays out).
 */
function Transcript({ sessionId, messages, compactions, streaming, thinking, live, busy, actions, ctx, working }: { sessionId: string; messages: ChatMessage[]; compactions: Compaction[]; streaming: string; thinking: string; live: Record<string, LiveTool>; busy: boolean; actions: boolean; ctx: Ctx; working: ReactNode }) {
  const nodes: Item[] = []
  messages.forEach((m, i) => {
    for (const c of compactions.filter((c) => c.through_message_id === m.id)) nodes.push({ key: `c${c.id}`, kind: 'other', el: <CompactionMark c={c} /> })
    if (m.role === 'user') {
      if (hasWords(m)) nodes.push({ key: `u${m.id}`, kind: 'other', el: <UserMessage m={m} />, user: true })
    } else {
      m.content.forEach((b, k) => {
        const key = `m${m.id}.${k}`
        const th = thought(b)
        if (th !== null) {
          if (th.trim()) nodes.push({ key, kind: 'step', step: { key, kind: 'thinking', text: th } })
        } else if (b.type === 'text') {
          if (b.text.trim()) nodes.push({ key, kind: 'text', text: b.text })
        } else if (b.type === 'tool_use' && b.name === 'delegate_task') {
          nodes.push({ key: b.id, kind: 'other', el: <DelegateCard input={b.input} result={ctx.results[b.id]} child={ctx.children[b.id]} /> })
        } else if (b.type === 'tool_use' && b.name === 'message_agent') {
          nodes.push({ key: b.id, kind: 'other', el: <MessageAgentCard input={b.input} result={ctx.results[b.id]} to={ctx.messaged[b.id]} /> })
        } else if (b.type === 'tool_use' && isArtifactCall(b.name, b.input) && !(ctx.results[b.id]?.is_error ?? ctx.live[b.id]?.result?.is_error)) {
          nodes.push({ key: b.id, kind: 'other', el: <ArtifactCall tool={b} ctx={ctx} /> })
        } else if (b.type === 'tool_use' && b.name === 'send_file' && !(ctx.results[b.id]?.is_error ?? ctx.live[b.id]?.result?.is_error)) {
          nodes.push({ key: b.id, kind: 'other', el: <SentFiles input={b.input} result={ctx.results[b.id]} live={ctx.live[b.id]} /> })
        } else if (b.type === 'tool_use') {
          nodes.push({ key: b.id, kind: 'step', step: { key: b.id, kind: 'tool', tool: b } })
          // A widget the agent made or changed shows under its call.
          const id = b.name === 'widget' && ['create', 'update'].includes(String(b.input.action)) && widgetId(ctx.results[b.id], ctx.live[b.id])
          if (id) nodes.push({ key: `${b.id}-widget`, kind: 'other', el: <WidgetCard id={id} /> })
        }
      })
    }
    if (actions && turnEnd(messages, i) && !(busy && i === messages.length - 1)) nodes.push({ key: `a${m.id}`, kind: 'other', el: <TurnActions sessionId={sessionId} messages={messages} index={i} /> })
  })
  // What the model is producing right now.
  if (thinking.trim()) nodes.push({ key: 'live-thinking', kind: 'step', step: { key: 'live-thinking', kind: 'thinking', text: thinking } })
  if (streaming) nodes.push({ key: 'live-text', kind: 'text', text: streaming })
  for (const [tid, l] of Object.entries(live)) {
    if (!l.name || messages.some((m) => m.content.some((b) => b.type === 'tool_use' && b.id === tid))) continue
    if (isArtifactCall(l.name, l.input) && !l.result?.is_error) {
      nodes.push({ key: tid, kind: 'other', el: <ArtifactCall tool={{ type: 'tool_use', id: tid, name: l.name, input: l.input ?? {} }} ctx={ctx} /> })
      continue
    }
    nodes.push({ key: tid, kind: 'step', step: { key: tid, kind: 'tool', tool: { type: 'tool_use', id: tid, name: l.name, input: l.input ?? {} }, live: l } })
  }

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

  return (
    <>
      {out.map((n) =>
        n.kind === 'group' ? (
          <Steps key={n.key} items={n.items} active={n.active} ctx={ctx} />
        ) : n.kind === 'text' ? (
          <Markdown key={n.key} text={n.text} />
        ) : n.kind === 'other' ? (
          <Fragment key={n.key}>{n.el}</Fragment>
        ) : null,
      )}
      {!activeGroup && working}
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
function Steps({ items, active, ctx }: { items: (Step | { key: string; kind: 'text'; text: string })[]; active: boolean; ctx: Ctx }) {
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
      <button type="button" onClick={() => setOpen(!expanded)} className="flex w-fit max-w-full cursor-pointer items-center gap-2 text-left text-fg-2 hover:text-fg">
        {expanded ? <ChevronDown size={14} className="shrink-0 text-fg-3" /> : <ChevronRight size={14} className="shrink-0 text-fg-3" />}
        <span className="truncate text-[13px]">{line.charAt(0).toUpperCase() + line.slice(1)}</span>
        {waitingOn && <Tag tone="warn" className="h-[20px]">{isHumanRequest(waitingOn) ? tr('human.needs', waitingOn.kind ?? '') : t('approval.needs')}</Tag>}
        {failed > 0 && <span className="shrink-0 font-mono text-[11px] text-err">{t('chat.steps.failed', { n: failed })}</span>}
        <span className={cx('shrink-0 font-mono text-[11px] text-fg-3', active && 'animate-pulse')}>{active ? t('chat.working') : ms >= 1000 ? duration(ms) : ''}</span>
      </button>
      {expanded && (
        <div className="ml-[6px] flex flex-col gap-2.5 border-l border-line-strong pl-[14px]">
          {items.map((s) =>
            s.kind === 'thinking' ? (
              <Thinking key={s.key} text={s.text} />
            ) : s.kind === 'text' ? (
              <div key={s.key} className="text-fg-2 [&_p]:text-[13px]">
                <Markdown text={s.text} />
              </div>
            ) : (
              <ToolCard key={s.key} name={s.tool.name} input={s.tool.input} result={ctx.results[s.tool.id]} live={s.live ?? ctx.live[s.tool.id]} approval={ctx.approvals[s.tool.id]} folded />
            ),
          )}
        </div>
      )}
    </div>
  )
}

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
      className="flex items-center gap-2 rounded-[6px] border border-black/15 bg-black/[0.06] px-2.5 py-1.5 whitespace-nowrap text-on-ink hover:bg-black/[0.1]"
    >
      {fileIcon(file.name, file.media_type)}
      <span className="min-w-0 truncate text-[12.5px] font-medium">{file.name}</span>
      <span className="font-mono text-[11px] opacity-60">{fileSize(file.size)}</span>
      {file.error && <TriangleAlert size={13} className="text-warn" />}
      <Download size={13} className="ml-auto opacity-70" />
    </a>
  )
}

type SentPart = Extract<ToolResultPart, { type: 'file' }>

/** A send_file call: the file the agent sent, to download (pictures show a preview). */
function SentFiles({ input, result, live }: { input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; live?: LiveTool }) {
  const files = (result?.content.filter((p) => p.type === 'file') as SentPart[] | undefined) ?? live?.result?.files
  if (!files) {
    const name = String(input.name || String(input.path ?? '').split('/').pop() || '')
    return (
      <div className="flex h-[54px] w-full max-w-[440px] items-center gap-2.5 rounded-ui border border-line-strong px-3 text-[13px] text-fg-2">
        <span className="text-fg-3">{fileIcon(name, '', 16)}</span>
        <span className="animate-pulse">{t('chat.sendingFile', { name })}</span>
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
                <img src={href} alt={f.name} className="mx-auto max-h-[280px] object-contain" />
              </a>
            )}
            <div className="flex items-center gap-2.5 px-3 py-2.5">
              <span className="flex size-[34px] shrink-0 items-center justify-center rounded-[6px] bg-surface text-fg-2">{fileIcon(f.name, f.media_type, 16)}</span>
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] font-medium">{f.name}</p>
                <p className="truncate font-mono text-[11px] text-fg-3">{[ext, fileSize(f.size), live?.vm].filter(Boolean).join(' · ')}</p>
              </div>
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
function DelegateCard({ input, result, child }: { input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; child?: SubagentRun }) {
  const [open, setOpen] = useState(false)
  const text = result?.content.filter((p) => p.type === 'text').map((p) => (p as { text: string }).text).join('\n') ?? ''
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

/** A message_agent call: what it wrote to the other agent, and the answer. */
function MessageAgentCard({ input, result, to }: { input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; to?: { session: string; agent: string } }) {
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
      {to && (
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
  name === 'widget' ? <LayoutDashboard size={15} /> : name === 'request_secret' ? <KeyRound size={15} /> : name === 'request_takeover' ? <Hand size={15} /> : name === 'bash' ? <SquareTerminal size={15} /> : ['read_file', 'write_file', 'edit_file', 'glob', 'grep'].includes(name) ? <FileText size={15} /> : name === 'browser' ? <Globe size={15} /> : name === 'computer' ? <Monitor size={15} /> : name === 'mcp' || name.startsWith('mcp__') ? <Plug size={15} /> : name === 'memory' || name === 'long_term_memory' ? <Brain size={15} /> : name === 'session_history' ? <History size={15} /> : name.includes('vm') ? <Server size={15} /> : <Wrench size={15} />

function ToolCard({ name, input, result, live, approval, folded }: { name: string; input: Record<string, unknown>; result?: Extract<Block, { type: 'tool_result' }>; live?: LiveTool; approval?: Approval; folded?: boolean }) {
  const parts: ToolResultPart[] | undefined = result?.content ?? (live?.result ? [{ type: 'text', text: live.result.text }, ...live.result.images.map((i) => ({ type: 'image' as const, ...i }))] : undefined)
  const isError = result?.is_error ?? live?.result?.is_error
  const done = !!parts
  const hasImage = parts?.some((p) => p.type === 'image')
  const [open, setOpen] = useState<boolean | null>(null)
  const waiting = approval?.status === 'pending' && !done
  // A secret or the screen: the person answers in the card, not with Approve.
  const human = isHumanRequest(approval)
  // Inside a folded group the group is what opens; a card there opens itself only when it needs a look.
  const expanded = open ?? (hasImage || (name === 'bash' && !folded) || !!isError || waiting)
  const text = parts?.filter((p) => p.type === 'text').map((p) => (p as { text: string }).text).join('\n') ?? ''
  const head = summary(name, input)

  return (
    <div className={cx('overflow-hidden rounded-ui border', waiting ? 'border-warn/70' : 'border-line-strong')}>
      <button onClick={() => setOpen(!expanded)} className="flex h-[38px] w-full cursor-pointer items-center gap-2.5 bg-surface/60 px-3 text-left">
        <span className="text-fg-2">{toolIcon(name)}</span>
        <span className="font-mono text-[13px]">{name.replace(/^mcp__/, '')}</span>
        {live?.vm && <Tag className="h-[20px]">{live.vm}</Tag>}
        {waiting && <Tag tone="warn" className="h-[20px]">{human ? tr('human.needs', approval!.kind ?? '') : t('approval.needs')}</Tag>}
        {!expanded && head && <span className="min-w-0 flex-1 truncate font-mono text-[12px] text-fg-3">{head}</span>}
        <span className="ml-auto flex items-center gap-2 font-mono text-[12px] text-fg-3">
          {live?.result && duration(live.result.duration_ms)}
          {waiting ? <Hourglass size={14} className="text-warn" /> : !done ? <span className="animate-pulse">{t('chat.toolRunning')}</span> : isError ? <X size={14} className="text-err" /> : <Check size={14} className="text-ok" />}
          {expanded ? <ChevronUp size={14} /> : <ChevronDown size={14} />}
        </span>
      </button>
      {expanded && !(human && waiting) && (
        <div className="flex flex-col gap-2 border-t border-line px-3 py-3 font-mono text-[12.5px] leading-relaxed">
          {name === 'bash' ? (
            <div className="whitespace-pre-wrap text-fg">$ {String(input.command ?? '')}</div>
          ) : (
            <div className="break-all whitespace-pre-wrap text-fg-2">{head || JSON.stringify(input, null, 1)}</div>
          )}
          {text && <div className={cx('max-h-[320px] overflow-y-auto whitespace-pre-wrap', isError ? 'text-err' : 'text-fg-2')}>{text}</div>}
          {parts
            ?.filter((p) => p.type === 'image')
            .map((p, i) => {
              const img = p as { media_type: string; data: string }
              return <img key={i} src={`data:${img.media_type};base64,${img.data}`} className="max-h-[360px] w-fit rounded border border-line" />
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
        <div className="flex items-center gap-3 border-t border-line px-3 py-2">
          {waiting ? (
            <>
              <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-fg-3">{t('approval.rule', { rule: approval.rule, when: until(approval.expires_at) })}</span>
              {approval.can_decide ? <DecideButtons a={approval} /> : <span className="text-[12px] text-fg-3">{t('approval.waitManager')}</span>}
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

function Composer({ sessionId, agentName, busy, queued, onStop, stopping }: { sessionId: string; agentName: string; busy: boolean; queued: number; onStop: () => void; stopping: boolean }) {
  const qc = useQueryClient()
  const { org } = useOrg()
  const [text, setText] = useState('')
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
    mutationFn: (interrupt: boolean) =>
      post(`/api/sessions/${sessionId}/messages`, {
        text,
        images: images.map(({ media_type, data }) => ({ media_type, data })),
        attachments: files.filter((f) => f.id).map((f) => f.id),
        interrupt,
      }),
    onSuccess: () => {
      setText('')
      setImages([])
      setFiles([])
      setProblem(undefined)
      qc.invalidateQueries({ queryKey: ['sessions-org'] })
    },
  })
  const ready = files.filter((f) => f.id).length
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
    <div className="px-6 pb-4">
      <div className={cx('mx-auto max-w-[760px] rounded-[8px] border bg-[#0e0e0e] transition-colors', dragging ? 'border-fg-2 border-dashed' : 'border-line-strong')}>
        {(images.length > 0 || files.length > 0) && (
          <div className="flex flex-wrap gap-2 px-3 pt-3">
            {images.map((i, k) => (
              <span key={`i${k}`} className={chip}>
                <ImageIcon size={13} /> <span className="max-w-[200px] truncate text-fg">{i.name}</span>
                <button type="button" className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => setImages(images.filter((_, j) => j !== k))}>
                  <X size={12} />
                </button>
              </span>
            ))}
            {files.map((f) => (
              <span key={f.key} className={cx(chip, f.error && 'border-err/60')} title={f.error}>
                {f.error ? <TriangleAlert size={13} className="text-err" /> : fileIcon(f.name, f.type, 13)}
                <span className="max-w-[200px] truncate text-fg">{f.name}</span>
                <span className={f.id || f.error ? 'text-fg-3' : 'text-fg-2'}>{f.error ? '' : f.id ? fileSize(f.size) : `${Math.round(f.progress * 100)}%`}</span>
                <button type="button" className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => remove(f)}>
                  <X size={12} />
                </button>
              </span>
            ))}
          </div>
        )}
        <textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => {
            if (e.clipboardData.files.length) {
              e.preventDefault()
              addFiles(e.clipboardData.files)
            }
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault()
              // While the agent works, Enter queues for its next step; Ctrl/⌘+Enter interrupts.
              if (canSend) send.mutate(busy && (e.metaKey || e.ctrlKey))
            }
          }}
          rows={2}
          placeholder={dragging ? t('chat.dropFiles') : busy ? t('chat.steerPlaceholder', { name: agentName }) : t('chat.message', { name: agentName })}
          className="block w-full resize-none bg-transparent px-3 pt-3 text-[14px] outline-none placeholder:text-fg-3"
        />
        <DictationStatus d={dictation} />
        <div className="flex items-center gap-2.5 px-3 pb-2.5">
          <button type="button" className="cursor-pointer text-fg-3 hover:text-fg" title={t('chat.attach')} aria-label={t('chat.attach')} onClick={() => fileRef.current?.click()}>
            <Paperclip size={15} />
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
            <button disabled={stopping} onClick={onStop} title={t('vm.stop')} aria-label={t('vm.stop')} data-testid="stop" className="ml-auto flex size-[30px] cursor-pointer items-center justify-center rounded-ui bg-ink text-on-ink disabled:opacity-40">
              <Square size={12} fill="currentColor" />
            </button>
          ) : (
            <button disabled={!canSend} onClick={() => send.mutate(false)} title={uploading ? t('chat.uploading') : busy ? t('chat.queueTitle') : undefined} aria-label={t('chat.send')} data-testid="send" className="ml-auto flex size-[30px] cursor-pointer items-center justify-center rounded-ui bg-ink text-on-ink disabled:opacity-40">
              <ArrowUp size={16} />
            </button>
          )}
        </div>
      </div>
      {(busy || queued > 0) && (
        <div className="mx-auto mt-1.5 flex max-w-[760px] justify-between px-0.5 font-mono text-[11px] text-fg-3">
          <span>{busy ? t('chat.steerHint') : ''}</span>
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

function RunContext({ detail, agent, status, usedVms, lastVm, toolCount, plan, subagents }: { detail?: SessionDetail; agent?: Agent; status: string; usedVms: string[]; lastVm?: string; toolCount: number; plan: Plan | null; subagents: Record<string, SubagentRun> }) {
  const [view, setView] = useState<'desktop' | 'terminal'>('desktop')
  // The computer the agent used last, so a run that switches back to one shows it.
  const vm = agent?.vms.find((v) => v.name === lastVm) ?? agent?.vms.find((v) => v.is_default) ?? agent?.vms[0]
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
    <div className="flex w-[270px] shrink-0 flex-col gap-4 overflow-y-auto px-4 pt-4 pb-4">
      <div className="flex items-center justify-between">
        <span className="label-caps whitespace-nowrap">{t('chat.runContext')}</span>
        <Segmented value={view} onChange={setView} options={[{ id: 'desktop', label: t('vm.tab.desktop') }, { id: 'terminal', label: t('vm.tab.terminal') }]} />
      </div>
      {plan && plan.steps.length > 0 && <PlanCard plan={plan} subagents={subagents} />}
      <div className="aspect-[16/10] overflow-hidden rounded-ui border border-line">
        {vm && agent?.can_manage !== false ? view === 'desktop' ? <VncView vmId={vm.id} viewOnly label={vm.name} /> : <TerminalView vmId={vm.id} /> : <div className="flex h-full items-center justify-center font-mono text-[12px] text-fg-3">{t('agents.noVm')}</div>}
      </div>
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
