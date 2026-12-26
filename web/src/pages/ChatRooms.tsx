import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUpRight, Bot, Check, Copy, Forward as ForwardIcon, Hash, LogOut, Pencil, Reply, UserPlus, Users, X } from 'lucide-react'
import { TOUCH, announce, usePageTitle } from '../components/a11y'
import { AgentCharacter, Character } from '../components/Character'
import { DictationStatus, MicButton, joinText, useDictation } from '../components/Dictation'
import { ForwardModal, ForwardedBlock, QuoteCard, showMessage } from '../components/Forward'
import { JumpToBottom } from '../components/JumpToBottom'
import { Markdown } from '../components/LazyMarkdown'
import { Fragment, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, del, patch, post, type Agent, type Member } from '../api'
import { MessageText, SendButton, messageBox, roundTool, sends } from '../components/MessageBox'
import { askConfirm, askText } from '../components/dialogs'
import { Button, Checkbox, copyText, cx, Dot, ErrorText, Field, Input, Modal, RowMenu, SearchBox, Segmented, Tag } from '../components/ui'
import { useOrg } from '../ctx'
import { clock } from '../format'
import { locale, t } from '../i18n'
import type { Room, RoomAgent, RoomDetail, RoomMessage } from '../rooms'
import { BackToChats } from '../components/BackToChats'

export function RoomAvatar({ room, size = 28 }: { room: Pick<Room, 'kind' | 'title'>; size?: number }) {
  const style = { width: size, height: size }
  if (room.kind === 'team')
    return (
      <span style={style} className="flex shrink-0 items-center justify-center rounded-[6px] bg-raised text-fg">
        <Hash size={13} />
      </span>
    )
  if (room.kind === 'group')
    return (
      <span style={style} className="flex shrink-0 items-center justify-center rounded-full bg-raised text-fg">
        <Users size={13} />
      </span>
    )
  return <Initial name={room.title} size={size} />
}

export function Initial({ name, size = 28 }: { name: string; size?: number }) {
  return (
    <span style={{ width: size, height: size }} className="flex shrink-0 items-center justify-center rounded-full bg-raised text-[12px] font-medium">
      {name.slice(0, 1).toUpperCase()}
    </span>
  )
}

/** The last message of a room as one line: "name: text", "you: text". */
export function roomPreview(r: Room, me: string) {
  if (!r.last) return r.kind === 'team' ? t('rooms.teamEmpty') : t('rooms.empty')
  if (r.last.kind === 'notice') return noticeText(r.last.body)
  const who = r.last.user_id === me ? t('rooms.you') : r.last.agent ? r.last.agent : r.kind === 'direct' ? null : r.last.user
  return who ? `${who}: ${r.last.body}` : r.last.body
}

/** A notice from Genesis X in a chat, in words; its body is JSON with a `code`. */
export function noticeText(body: string) {
  let n: { code?: string; agent?: string; by?: string; limit?: number; error?: string }
  try {
    n = JSON.parse(body)
  } catch {
    return body
  }
  const vars = { agent: n.agent ?? '', by: n.by ?? '', n: n.limit ?? 0, error: n.error ?? '' }
  switch (n.code) {
    case 'agent_added':
      return t('rooms.notice.added', vars)
    case 'agent_removed':
      return t('rooms.notice.removed', vars)
    case 'agent_failed':
      return n.error ? t('rooms.notice.failedWhy', vars) : t('rooms.notice.failed', vars)
    case 'agent_waiting':
      return t('rooms.notice.waiting', vars)
    case 'agent_streak':
      return t('rooms.notice.streak', vars)
    default:
      return body
  }
}

/** Agents to pick for a chat: those that have a computer to work on. */
function AgentChoices({ agents, picked, toggle, have = [] }: { agents: Agent[]; picked: string[]; toggle: (id: string) => void; have?: string[] }) {
  const choices = agents.filter((a) => !have.includes(a.id))
  if (choices.length === 0) return <p className="px-2 text-[13px] text-fg-2">{t('rooms.noAgentsToAdd')}</p>
  return (
    <>
      {choices.map((a) => (
        <label key={a.id} className={cx('flex cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5', a.vms.length === 0 && 'opacity-40', picked.includes(a.id) ? 'bg-raised' : 'hover:bg-raised/60')}>
          <Checkbox checked={picked.includes(a.id)} label={a.name} onChange={() => a.vms.length > 0 && toggle(a.id)} />
          <Character character={a.character} color={a.character_color} size={28} />
          <span className="min-w-0 flex-1">
            <span className="block text-[13.5px]">{a.name}</span>
            <span className="block truncate font-mono text-[11px] text-fg-3">{a.vms.length ? a.description || (a.model_rule?.name ?? a.model) : t('agents.noVm')}</span>
          </span>
        </label>
      ))}
    </>
  )
}

/** Start a chat: with an agent (its conversation), or with one or more people. */
export function NewChat({ onClose }: { onClose: () => void }) {
  const { org, me } = useOrg()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [mode, setMode] = useState<'agent' | 'people'>('agent')
  const [q, setQ] = useState('')
  const [picked, setPicked] = useState<string[]>([])
  const [pickedAgents, setPickedAgents] = useState<string[]>([])
  const [name, setName] = useState('')
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const members = useQuery({ queryKey: ['members', org.id], queryFn: () => api<Member[]>(`/api/orgs/${org.id}/members`), enabled: mode === 'people' })
  const startAgent = useMutation({
    // One conversation per agent: yours, made the first time.
    mutationFn: (agent: string) => post<{ id: string }>(`/api/agents/${agent}/chat`),
    onSuccess: (s) => {
      onClose()
      nav(`/chat/${s.id}`)
    },
  })
  const startRoom = useMutation({
    mutationFn: () => post<{ id: string }>(`/api/orgs/${org.id}/rooms`, { user_ids: picked, agent_ids: pickedAgents, name }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      onClose()
      nav(`/chat/room/${r.id}`)
    },
  })
  const ql = q.toLowerCase()
  const people = (members.data ?? []).filter((m) => m.user_id !== me.id && (m.name + m.email).toLowerCase().includes(ql))
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]))
  const toggleAgent = (id: string) => setPickedAgents((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]))
  const group = picked.length > 1 || pickedAgents.length > 0
  const agentMatches = (agents.data ?? []).filter((a) => a.name.toLowerCase().includes(ql))

  return (
    <Modal
      title={t('rooms.newTitle')}
      subtitle={t('rooms.newSubtitle', { org: org.name })}
      onClose={onClose}
      width={460}
      footer={
        mode === 'people' ? (
          <>
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button variant="primary" disabled={picked.length + pickedAgents.length === 0 || startRoom.isPending} onClick={() => startRoom.mutate()}>
              {group ? t('rooms.startGroup') : t('rooms.startDirect')}
            </Button>
          </>
        ) : undefined
      }
    >
      <div className="flex flex-col gap-4">
        <Segmented
          value={mode}
          onChange={setMode}
          options={[
            { id: 'agent', label: t('rooms.agent') },
            { id: 'people', label: t('rooms.people') },
          ]}
          className="self-start"
        />
        <SearchBox value={q} onChange={setQ} placeholder={mode === 'agent' ? t('rooms.searchAgents') : t('rooms.searchPeople')} />
        {mode === 'agent' ? (
          <div className="-mx-2 flex max-h-[320px] flex-col overflow-y-auto">
            {agents.data?.length === 0 && <p className="px-2 text-[13px] text-fg-2">{t('chat.noAgents')}</p>}
            {agents.data
              ?.filter((a) => a.name.toLowerCase().includes(ql))
              .map((a) => (
                <button key={a.id} disabled={a.vms.length === 0 || startAgent.isPending} onClick={() => startAgent.mutate(a.id)} className="flex cursor-pointer items-center gap-3 rounded-ui px-2 py-2 text-left hover:bg-raised disabled:opacity-40">
                  <Initial name={a.name} />
                  <span className="min-w-0 flex-1">
                    <span className="block text-[14px]">{a.name}</span>
                    <span className="block truncate font-mono text-[11.5px] text-fg-3">
                      {a.model_rule?.name ?? a.model} · {a.vms.length ? a.vms.map((v) => v.name).join(', ') : t('agents.noVm')}
                    </span>
                  </span>
                </button>
              ))}
            <ErrorText error={startAgent.error} />
          </div>
        ) : (
          <>
            <div className="-mx-2 flex max-h-[320px] flex-col gap-0.5 overflow-y-auto">
              {members.data && people.length === 0 && <p className="px-2 text-[13px] text-fg-2">{t('rooms.noPeople')}</p>}
              {people.map((m) => (
                <label key={m.user_id} className={cx('flex cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5', picked.includes(m.user_id) ? 'bg-raised' : 'hover:bg-raised/60')}>
                  <Checkbox checked={picked.includes(m.user_id)} label={m.name} onChange={() => toggle(m.user_id)} />
                  <Initial name={m.name} size={26} />
                  <span className="min-w-0 flex-1">
                    <span className="block text-[13.5px]">{m.name}</span>
                    <span className="block truncate font-mono text-[11px] text-fg-3">{m.email}</span>
                  </span>
                </label>
              ))}
              {agentMatches.length > 0 && (
                <>
                  <p className="label-caps mt-3 mb-1 px-2 !text-[10.5px]">{t('rooms.agentsInChat')}</p>
                  <AgentChoices agents={agentMatches} picked={pickedAgents} toggle={toggleAgent} />
                </>
              )}
            </div>
            {group && (
              <Field label={t('rooms.groupName')} hint={t('rooms.groupNameHint')}>
                <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t('rooms.groupNamePlaceholder')} maxLength={80} />
              </Field>
            )}
            {!group && <p className="text-[12.5px] text-fg-3">{t('rooms.pickHint')}</p>}
            <ErrorText error={startRoom.error} />
          </>
        )}
      </div>
    </Modal>
  )
}

/** Add people to a group chat. */
function AddPeople({ room, onClose }: { room: RoomDetail; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [q, setQ] = useState('')
  const [picked, setPicked] = useState<string[]>([])
  const members = useQuery({ queryKey: ['members', org.id], queryFn: () => api<Member[]>(`/api/orgs/${org.id}/members`) })
  const inside = new Set(room.members.map((m) => m.user_id))
  const people = (members.data ?? []).filter((m) => !inside.has(m.user_id) && (m.name + m.email).toLowerCase().includes(q.toLowerCase()))
  const add = useMutation({
    mutationFn: () => post(`/api/rooms/${room.id}/members`, { user_ids: picked }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['room', room.id] })
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      onClose()
    },
  })
  return (
    <Modal
      title={t('rooms.addPeople')}
      subtitle={room.title}
      onClose={onClose}
      width={440}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={picked.length === 0 || add.isPending} onClick={() => add.mutate()}>
            {t('common.add')}
          </Button>
        </>
      }
    >
      <SearchBox value={q} onChange={setQ} placeholder={t('rooms.searchPeople')} className="mb-3" />
      <div className="-mx-2 flex max-h-[300px] flex-col gap-0.5 overflow-y-auto">
        {members.data && people.length === 0 && <p className="px-2 text-[13px] text-fg-2">{t('rooms.noPeople')}</p>}
        {people.map((m) => (
          <label key={m.user_id} className="flex cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5 hover:bg-raised/60">
            <Checkbox checked={picked.includes(m.user_id)} label={m.name} onChange={() => setPicked((p) => (p.includes(m.user_id) ? p.filter((x) => x !== m.user_id) : [...p, m.user_id]))} />
            <Initial name={m.name} size={26} />
            <span className="text-[13.5px]">{m.name}</span>
          </label>
        ))}
      </div>
      <ErrorText error={add.error} />
    </Modal>
  )
}

/** Add agents to a group or team chat. */
function AddAgents({ room, onClose }: { room: RoomDetail; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [q, setQ] = useState('')
  const [picked, setPicked] = useState<string[]>([])
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  // A team's chat takes the team's agents and org-wide ones.
  const fits = (agents.data ?? []).filter((a) => (room.kind !== 'team' || !a.team_id || a.team_id === room.team_id) && a.name.toLowerCase().includes(q.toLowerCase()))
  const add = useMutation({
    mutationFn: () => post(`/api/rooms/${room.id}/agents`, { agent_ids: picked }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['room', room.id] })
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      onClose()
    },
  })
  return (
    <Modal
      title={t('rooms.addAgents')}
      subtitle={t('rooms.addAgentsSub')}
      onClose={onClose}
      width={460}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={picked.length === 0 || add.isPending} onClick={() => add.mutate()}>
            {t('common.add')}
          </Button>
        </>
      }
    >
      <SearchBox value={q} onChange={setQ} placeholder={t('rooms.searchAgents')} className="mb-3" />
      <div className="-mx-2 flex max-h-[300px] flex-col gap-0.5 overflow-y-auto">
        {agents.data && <AgentChoices agents={fits} picked={picked} toggle={(id) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]))} have={room.agents.map((a) => a.agent_id)} />}
      </div>
      <ErrorText error={add.error} />
    </Modal>
  )
}

/** A message's words, or what it forwards when it adds none. */
const said = (m: RoomMessage) => m.body || m.forwarded?.text || ''
const who = (m: RoomMessage) => m.agent ?? m.user ?? t('rooms.formerMember')

/** Who wrote a message, so consecutive ones by the same author group under one header. */
const author = (m: RoomMessage) => (m.kind === 'notice' ? 'notice' : m.agent_id ? `a:${m.agent_id}` : `u:${m.user_id}`)
const working = (a: RoomAgent) => a.status === 'running' || a.status === 'queued'

const day = (iso: string) => new Date(iso).toDateString()
const dayLabel = (iso: string) => {
  const d = new Date(iso)
  const today = new Date()
  if (d.toDateString() === today.toDateString()) return t('rooms.today')
  const y = new Date(today)
  y.setDate(today.getDate() - 1)
  if (d.toDateString() === y.toDateString()) return t('time.yesterday')
  return d.toLocaleDateString(locale(), { year: 'numeric', month: 'short', day: 'numeric', weekday: 'short' })
}
const time = (iso: string) => new Date(iso).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit', hour12: false })

/** A chat with people: messages, a composer, and who is in it. */
export function RoomView({ id }: { id: string }) {
  const { me, org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const room = useQuery({ queryKey: ['room', id], queryFn: () => api<RoomDetail>(`/api/rooms/${id}`) })
  const [older, setOlder] = useState<RoomMessage[]>([])
  const [moreOlder, setMoreOlder] = useState<boolean | null>(null)
  const [adding, setAdding] = useState(false)
  const [addingAgents, setAddingAgents] = useState(false)
  const [reply, setReply] = useState<RoomMessage | null>(null)
  const [forwarding, setForwarding] = useState<RoomMessage | null>(null)
  const [copied, setCopied] = useState<number | null>(null)
  const scroller = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  const read = useRef(0)
  const d = room.data
  const messages = useMemo(() => [...older, ...(d?.messages ?? [])], [older, d])
  const hasMore = moreOlder ?? d?.has_more ?? false
  const busyAgents = d?.agents.filter(working) ?? []

  useEffect(() => {
    const el = scroller.current
    if (el && stick.current) el.scrollTop = el.scrollHeight
  }, [messages, busyAgents.length])

  // What is on screen counts as read.
  useEffect(() => {
    if (!d) return
    read.current = Math.max(read.current, d.last_read_id)
    const last = d.messages[d.messages.length - 1]
    const mark = () => {
      if (last && last.id > read.current && document.visibilityState === 'visible') {
        read.current = last.id
        post(`/api/rooms/${id}/read`, { upto: last.id }).then(() => qc.invalidateQueries({ queryKey: ['rooms', org.id] }))
      }
    }
    mark()
    document.addEventListener('visibilitychange', mark)
    return () => document.removeEventListener('visibilitychange', mark)
  }, [d, id, org.id, qc])

  const loadOlder = useMutation({
    mutationFn: () => api<RoomDetail>(`/api/rooms/${id}?before=${messages[0]?.id}`),
    onSuccess: (r) => {
      const el = scroller.current
      const from = el ? el.scrollHeight - el.scrollTop : 0
      stick.current = false
      setOlder((o) => [...r.messages, ...o])
      setMoreOlder(r.has_more)
      requestAnimationFrame(() => {
        if (el) el.scrollTop = el.scrollHeight - from
      })
    },
  })
  const rename = useMutation({
    mutationFn: (name: string) => patch(`/api/rooms/${id}`, { name }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['room', id] })
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
    },
  })
  const removeAgent = useMutation({
    mutationFn: (agent: string) => del(`/api/rooms/${id}/agents/${agent}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['room', id] })
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
    },
  })
  const leave = useMutation({
    mutationFn: () => del(`/api/rooms/${id}/members/me`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      nav('/chat')
    },
  })

  usePageTitle(d?.title)
  const [details, setDetails] = useState(false)

  if (room.error)
    return (
      <div className="min-w-0 flex-1 p-4 md:p-8">
        <BackToChats />
        <ErrorText error={room.error} />
      </div>
    )
  const kindLabel = d
    ? (d.kind === 'team' ? t('rooms.kindTeam', { n: d.members.length }) : d.kind === 'group' ? t('rooms.kindGroup', { n: d.members.length }) : t('rooms.kindDirect')) + (d.agents.length ? ` · ${t('rooms.agentCount', { n: d.agents.length })}` : '')
    : ''

  // Who is here and what you can change about it: beside the chat, or in a sheet where it is narrow.
  const people = (
    <>
      <div className="flex-1 overflow-y-auto py-2">
        {d?.members.map((m) => (
          <div key={m.user_id} className="flex items-center gap-3 px-4 py-1.5">
            <Initial name={m.name} size={26} />
            <span className="min-w-0 flex-1 truncate text-[13px]">{m.name}</span>
            {m.user_id === me.id && <span className="font-mono text-[11px] text-fg-3">{t('rooms.you')}</span>}
            {m.role === 'maintainer' && <Tag>{t('role.maintainer')}</Tag>}
          </div>
        ))}
        {d && d.kind !== 'direct' && (
          <>
            <div className="mt-3 flex items-center justify-between px-4 pb-1">
              <span className="label-caps">{t('rooms.agents')}</span>
              <span className="font-mono text-[11px] text-fg-3">{d.agents.length || ''}</span>
            </div>
            {d.agents.map((a) => (
              <div key={a.agent_id} className="group flex items-center gap-3 px-4 py-1.5">
                <AgentCharacter id={a.agent_id} size={28} working={working(a)} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13px]">{a.name}</span>
                  <span className="flex items-center gap-1.5 font-mono text-[11px] text-fg-3">
                    <Dot status={working(a) ? 'running' : a.status === 'error' ? 'error' : a.status === 'waiting' ? 'waiting' : 'idle'} />
                    {working(a) ? t('rooms.agentWorking') : a.status === 'waiting' ? t('rooms.agentWaiting') : a.status === 'error' ? t('rooms.agentFailed') : t('rooms.agentReady', { name: a.name })}
                  </span>
                </span>
                {a.session_id && (
                  <button title={t('rooms.agentSession')} className="hit cursor-pointer text-fg-3 opacity-0 group-hover:opacity-100 hover:text-fg focus-visible:opacity-100 pointer-coarse:opacity-100" aria-label={`${a.name}: ${t('rooms.agentSession')}`} onClick={() => nav(`/chat/${a.session_id}`)}>
                    <ArrowUpRight size={14} />
                  </button>
                )}
                <button title={t('rooms.removeAgent')} className="hit cursor-pointer text-fg-3 opacity-0 group-hover:opacity-100 hover:text-err focus-visible:opacity-100 pointer-coarse:opacity-100" aria-label={`${a.name}: ${t('rooms.removeAgent')}`} disabled={removeAgent.isPending} onClick={async () => (await askConfirm(t('rooms.removeAgentConfirm', { name: a.name }), t('rooms.removeAgent'))) && removeAgent.mutate(a.agent_id)}>
                  <X size={14} />
                </button>
              </div>
            ))}
            {d.agents.length === 0 && <p className="px-4 py-1 text-[12px] leading-relaxed text-fg-3">{t('rooms.noAgents')}</p>}
            <ErrorText error={removeAgent.error} />
          </>
        )}
      </div>
      {d?.kind === 'team' && (
        <div className="flex flex-col gap-1 border-t border-line p-3">
          <p className="px-1 pb-2 text-[12.5px] leading-relaxed text-fg-3">{t('rooms.teamNote', { team: d.title })}</p>
          <Button variant="ghost" icon={<Bot size={14} />} className="justify-start" onClick={() => setAddingAgents(true)}>
            {t('rooms.addAgents')}
          </Button>
        </div>
      )}
      {d?.kind === 'group' && (
        <div className="flex flex-col gap-1 border-t border-line p-3">
          <Button variant="ghost" icon={<UserPlus size={14} />} className="justify-start" onClick={() => setAdding(true)}>
            {t('rooms.addPeople')}
          </Button>
          <Button variant="ghost" icon={<Bot size={14} />} className="justify-start" onClick={() => setAddingAgents(true)}>
            {t('rooms.addAgents')}
          </Button>
          <Button variant="ghost" icon={<LogOut size={14} />} className="justify-start !text-err" disabled={leave.isPending} onClick={async () => (await askConfirm(t('rooms.leaveConfirm'), t('rooms.leave'))) && leave.mutate()}>
            {t('rooms.leave')}
          </Button>
          <ErrorText error={leave.error ?? rename.error} />
        </div>
      )}
    </>
  )

  return (
    <>
      <div className="flex min-w-0 flex-1 flex-col border-line md:border-r">
        <div className="flex h-[60px] shrink-0 items-center gap-1 border-b border-line px-2 md:gap-3 md:px-6">
          <BackToChats />
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2 text-[15px] font-semibold">
              {d?.kind === 'team' && <Hash size={15} aria-hidden className="shrink-0 text-fg-2" />}
              {d?.kind === 'group' && <Users size={15} aria-hidden className="shrink-0 text-fg-2" />}
              <h1 className="truncate">{d?.title}</h1>
              {d?.kind === 'group' && (
                <button type="button" title={t('rooms.rename')} aria-label={t('rooms.rename')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={async () => {
                  const n = await askText({ title: t('rooms.rename'), label: t('rooms.renamePrompt'), action: t('common.save'), value: d.name ?? '', optional: true })
                  if (n !== null) rename.mutate(n)
                }}>
                  <Pencil size={13} />
                </button>
              )}
            </div>
            <div className="truncate font-mono text-[11.5px] text-fg-3">{kindLabel}</div>
          </div>
          <button type="button" title={t('rooms.members')} aria-label={t('rooms.members')} className={cx(roundTool, 'xl:hidden')} onClick={() => setDetails(true)}>
            <Users size={18} aria-hidden />
          </button>
        </div>
        <div
          ref={scroller}
          onScroll={(e) => {
            const el = e.currentTarget
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80
          }}
          role="log"
          aria-label={t('chat.conversation', { name: d?.title ?? '' })}
          tabIndex={0}
          className="flex-1 overflow-y-auto overscroll-contain px-4 py-5 focus-visible:outline-offset-[-2px] md:px-6"
        >
          <div className="mx-auto flex max-w-[760px] flex-col">
            {hasMore && (
              <button className="mb-4 cursor-pointer self-center font-mono text-[12px] text-fg-3 hover:text-fg" disabled={loadOlder.isPending} onClick={() => loadOlder.mutate()}>
                {t('rooms.older')}
              </button>
            )}
            {d && messages.length === 0 && <p className="py-10 text-center text-[14px] text-fg-3">{d.kind === 'team' ? t('rooms.teamEmptyBody', { team: d.title }) : t('rooms.emptyBody')}</p>}
            {messages.map((m, i) => {
              const prev = messages[i - 1]
              const newDay = !prev || day(prev.created_at) !== day(m.created_at)
              const head = newDay || !prev || author(prev) !== author(m) || new Date(m.created_at).getTime() - new Date(prev.created_at).getTime() > 5 * 60_000
              if (m.kind === 'notice')
                return (
                  <Fragment key={m.id}>
                    {newDay && (
                      <div className="my-3 flex items-center gap-3 font-mono text-[11px] text-fg-3">
                        <span className="h-px flex-1 bg-line" />
                        {dayLabel(m.created_at)}
                        <span className="h-px flex-1 bg-line" />
                      </div>
                    )}
                    <p className="my-3 text-center text-[12.5px] text-fg-3">
                      {noticeText(m.body)} <span className="font-mono text-[10.5px]">{time(m.created_at)}</span>
                    </p>
                  </Fragment>
                )
              return (
                <Fragment key={m.id}>
                  {newDay && (
                    <div className="my-3 flex items-center gap-3 font-mono text-[11px] text-fg-3">
                      <span className="h-px flex-1 bg-line" />
                      {dayLabel(m.created_at)}
                      <span className="h-px flex-1 bg-line" />
                    </div>
                  )}
                  <div id={`msg-${m.id}`} className={cx('group relative -mx-2 flex gap-3 rounded-ui px-2 py-0.5 hover:bg-surface/60', head ? 'mt-3 first:mt-0' : 'mt-0.5')}>
                    <div className="pointer-events-none absolute -top-3 right-2 z-10 flex gap-0.5 rounded-ui border border-line-strong bg-surface p-0.5 opacity-0 shadow-xl group-hover:pointer-events-auto group-hover:opacity-100 focus-within:opacity-100 pointer-coarse:hidden">
                      {[
                        { icon: <Reply size={14} />, label: t('chat.reply'), run: () => setReply(m) },
                        { icon: <ForwardIcon size={14} />, label: t('chat.forward'), run: () => setForwarding(m) },
                        {
                          icon: copied === m.id ? <Check size={14} /> : <Copy size={14} />,
                          label: t('common.copy'),
                          run: () => navigator.clipboard?.writeText(said(m)).then(() => (setCopied(m.id), setTimeout(() => setCopied(null), 1500))),
                        },
                      ].map((b) => (
                        <button key={b.label} type="button" title={b.label} aria-label={b.label} onClick={b.run} className="flex h-[26px] w-7 cursor-pointer items-center justify-center rounded-[4px] text-fg-2 hover:bg-raised hover:text-fg">
                          {b.icon}
                        </button>
                      ))}
                    </div>
                    {head ? m.agent_id ? <AgentCharacter id={m.agent_id} size={30} /> : <Initial name={m.user ?? '?'} size={30} /> : <span className="w-[30px] shrink-0 pt-0.5 text-right font-mono text-[10px] text-fg-3 opacity-0 group-hover:opacity-100">{time(m.created_at)}</span>}
                    <div className="min-w-0 flex-1">
                      {head && (
                        <div className="mb-0.5 flex items-baseline gap-2">
                          <span className="text-[13.5px] font-semibold">{m.agent ?? m.user ?? t('rooms.formerMember')}</span>
                          {m.agent_id && <Tag>{t('common.agentTag')}</Tag>}
                          {m.user_id && m.user_id === me.id && <span className="font-mono text-[11px] text-fg-3">{t('rooms.you')}</span>}
                          <span className="font-mono text-[11px] text-fg-3">{time(m.created_at)}</span>
                        </div>
                      )}
                      {m.reply_to && <QuoteCard who={m.reply_to.who ?? t('rooms.formerMember')} text={m.reply_to.body ?? t('chat.replyGone')} onClick={() => showMessage(m.reply_to!.id)} className="my-1 max-w-[460px]" />}
                      {m.forwarded && (
                        <div className="my-1 max-w-[560px]">
                          <ForwardedBlock from={m.forwarded.from} text={m.forwarded.text} />
                        </div>
                      )}
                      {m.body && (m.agent_id ? <Markdown text={m.body} /> : <p className="text-[14px] leading-relaxed break-words whitespace-pre-wrap">{m.body}</p>)}
                    </div>
                    <span className="hidden shrink-0 pt-1 pointer-coarse:block">
                      <RowMenu
                        label={t('chat.messageActions')}
                        items={[
                          { label: t('chat.reply'), onClick: () => setReply(m) },
                          { label: t('chat.forward'), onClick: () => setForwarding(m) },
                          { label: t('common.copy'), onClick: () => void copyText(said(m)).then((ok) => ok && announce(t('common.copied'))) },
                        ]}
                      />
                    </span>
                  </div>
                </Fragment>
              )
            })}
            {busyAgents.length > 0 && (
              <p className="mt-4 flex items-center gap-2 font-mono text-[12px] text-fg-3">
                <span className="size-1.5 animate-pulse rounded-full bg-fg-3" />
                {t('rooms.agentsWorking', { names: busyAgents.map((a) => a.name).join(', ') })}
              </p>
            )}
          </div>
        </div>
        <JumpToBottom scroller={scroller} onJump={() => (stick.current = true)} />
        {d && <RoomComposer room={d} reply={reply} onReplyDone={() => setReply(null)} onSent={() => (stick.current = true)} />}
      </div>
      <aside aria-label={t('rooms.members')} className="hidden w-[270px] shrink-0 flex-col xl:flex">
        <div className="flex h-[60px] shrink-0 items-center justify-between border-b border-line px-4">
          <h2 className="label-caps">{t('rooms.members')}</h2>
          <span className="font-mono text-[11px] text-fg-3">{d?.members.length}</span>
        </div>
        {people}
      </aside>
      {details && (
        <Modal title={t('rooms.members')} subtitle={kindLabel} width={420} onClose={() => setDetails(false)}>
          <div className="-mx-4 flex flex-col">{people}</div>
        </Modal>
      )}
      {adding && d && <AddPeople room={d} onClose={() => setAdding(false)} />}
      {addingAgents && d && <AddAgents room={d} onClose={() => setAddingAgents(false)} />}
      {forwarding && <ForwardModal source={{ room_message: forwarding.id }} preview={{ who: forwarding.forwarded && !forwarding.body ? forwarding.forwarded.from : who(forwarding), text: said(forwarding) }} onClose={() => setForwarding(null)} />}
    </>
  )
}

function RoomComposer({ room, reply, onReplyDone, onSent }: { room: RoomDetail; reply: RoomMessage | null; onReplyDone: () => void; onSent: () => void }) {
  const qc = useQueryClient()
  const { org } = useOrg()
  const [text, setText] = useState('')
  const dictation = useDictation(org.id, (said) => setText((cur) => joinText(cur, said)))
  const ta = useRef<HTMLTextAreaElement>(null)
  const send = useMutation({
    mutationFn: (body: string) => post<RoomMessage>(`/api/rooms/${room.id}/messages`, { body, reply_to: reply?.id }),
    onSuccess: (m) => {
      setText('')
      onReplyDone()
      onSent()
      qc.setQueryData<RoomDetail>(['room', room.id], (d) => (d && !d.messages.some((x) => x.id === m.id) ? { ...d, messages: [...d.messages, m] } : d))
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
    },
  })
  // Opening a chat on a phone must not raise the keyboard over it.
  useEffect(() => {
    if (reply || !matchMedia(TOUCH).matches) ta.current?.focus()
  }, [room.id, reply])
  const submit = () => {
    if (text.trim() && !send.isPending) send.mutate(text)
  }
  const placeholder = room.kind === 'team' ? t('rooms.messageTeam', { name: room.title }) : t('chat.message', { name: room.title })
  return (
    <div className="px-3 pt-2 pb-[max(0.75rem,env(safe-area-inset-bottom))] md:px-6 md:pb-5">
      <div className={cx('mx-auto max-w-[760px]', messageBox)}>
        {reply && (
          <div className="mx-3 mt-3 flex items-center gap-2.5 rounded-[4px] border-l-2 border-line-strong bg-raised px-2.5 py-1.5">
            <Reply size={14} className="shrink-0 text-fg-2" />
            <button type="button" className="min-w-0 flex-1 cursor-pointer text-left" onClick={() => showMessage(reply.id)}>
              <span className="block truncate text-[12px] font-semibold text-fg-2">{t('chat.replyingTo', { name: who(reply) })}</span>
              <span className="block truncate text-[12px] text-fg-3">{said(reply)}</span>
            </button>
            <button type="button" title={t('common.cancel')} aria-label={t('common.cancel')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={onReplyDone}>
              <X size={14} />
            </button>
          </div>
        )}
        <MessageText
          box={ta}
          value={text}
          aria-label={placeholder}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && reply) onReplyDone()
            if (sends(e)) {
              e.preventDefault()
              submit()
            }
          }}
          placeholder={placeholder}
          className="px-4 pt-3.5"
        />
        <DictationStatus d={dictation} />
        <div className="flex items-center gap-1 p-1.5">
          <MicButton d={dictation} />
          <span className={cx('min-w-0 truncate pl-2.5 text-[12px] text-fg-3', !room.agents.length && 'pointer-coarse:hidden')}>{room.agents.length ? t('rooms.mentionHint', { name: room.agents[0].name }) : t('rooms.enterHint')}</span>
          <SendButton label={t('chat.send')} disabled={!text.trim() || send.isPending} onClick={submit} />
        </div>
        <ErrorText error={send.error ?? dictation.error} />
      </div>
    </div>
  )
}

/** One line in the chat list. */
export function ListRow({ active, avatar, title, time, sub, state, unread, onClick }: { active: boolean; avatar: React.ReactNode; title: string; time: string; sub: string; state?: React.ReactNode; unread?: number; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} aria-current={active ? 'page' : undefined} className={cx('flex w-full cursor-pointer gap-3 border-b border-line px-4 py-3 text-left focus-visible:outline-offset-[-2px]', active ? 'bg-surface' : 'hover:bg-surface/50')}>
      {avatar}
      <span className="min-w-0 flex-1">
        <span className="flex items-center justify-between gap-2">
          <span className={cx('truncate text-[14px]', unread ? 'font-semibold' : 'font-medium')}>{title}</span>
          <span className="shrink-0 font-mono text-[11px] text-fg-3">{time}</span>
        </span>
        <span className="mt-0.5 flex items-center gap-1.5 text-[12.5px]">
          {state}
          <span className={cx('min-w-0 flex-1 truncate', unread ? 'text-fg' : 'text-fg-2')}>{sub}</span>
          {!!unread && <span className="shrink-0 rounded-full bg-ink px-1.5 font-mono text-[10.5px] leading-[17px] font-medium text-on-ink">{unread}<span className="sr-only"> {t('home.unreadMessages')}</span></span>}
        </span>
      </span>
    </button>
  )
}

export { clock }
