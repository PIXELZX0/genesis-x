import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUp, Hash, LogOut, Pencil, UserPlus, Users } from 'lucide-react'
import { Fragment, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, del, patch, post, type Agent, type Member, type SessionListItem } from '../api'
import { Button, Checkbox, cx, ErrorText, Field, Input, Modal, SearchBox, Segmented, Tag } from '../components/ui'
import { useOrg } from '../ctx'
import { clock } from '../format'
import { locale, t } from '../i18n'
import type { Room, RoomDetail, RoomMessage } from '../rooms'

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
  const who = r.last.user_id === me ? t('rooms.you') : r.kind === 'direct' ? null : r.last.user
  return who ? `${who}: ${r.last.body}` : r.last.body
}

/** Start a chat: with an agent (its conversation), or with one or more people. */
export function NewChat({ onClose, sessions }: { onClose: () => void; sessions: SessionListItem[] }) {
  const { org, me } = useOrg()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [mode, setMode] = useState<'agent' | 'people'>('agent')
  const [q, setQ] = useState('')
  const [picked, setPicked] = useState<string[]>([])
  const [name, setName] = useState('')
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const members = useQuery({ queryKey: ['members', org.id], queryFn: () => api<Member[]>(`/api/orgs/${org.id}/members`), enabled: mode === 'people' })
  const startAgent = useMutation({
    mutationFn: async (agent: string) => {
      // One conversation per agent: reopen yours when there is one.
      const mine = sessions.find((s) => s.agent_id === agent && s.kind === 'chat' && s.mine)
      return mine ? { id: mine.id } : post<{ id: string }>(`/api/agents/${agent}/sessions`)
    },
    onSuccess: (s) => {
      onClose()
      nav(`/chat/${s.id}`)
    },
  })
  const startRoom = useMutation({
    mutationFn: () => post<{ id: string }>(`/api/orgs/${org.id}/rooms`, { user_ids: picked, name }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      onClose()
      nav(`/chat/room/${r.id}`)
    },
  })
  const ql = q.toLowerCase()
  const people = (members.data ?? []).filter((m) => m.user_id !== me.id && (m.name + m.email).toLowerCase().includes(ql))
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]))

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
            <Button variant="primary" disabled={picked.length === 0 || startRoom.isPending} onClick={() => startRoom.mutate()}>
              {picked.length > 1 ? t('rooms.startGroup') : t('rooms.startDirect')}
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
                      {a.model} · {a.vms.length ? a.vms.map((v) => v.name).join(', ') : t('agents.noVm')}
                    </span>
                  </span>
                </button>
              ))}
            <ErrorText error={startAgent.error} />
          </div>
        ) : (
          <>
            <div className="-mx-2 flex max-h-[280px] flex-col gap-0.5 overflow-y-auto">
              {members.data && people.length === 0 && <p className="px-2 text-[13px] text-fg-2">{t('rooms.noPeople')}</p>}
              {people.map((m) => (
                <label key={m.user_id} className={cx('flex cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5', picked.includes(m.user_id) ? 'bg-raised' : 'hover:bg-raised/60')}>
                  <Checkbox checked={picked.includes(m.user_id)} onChange={() => toggle(m.user_id)} />
                  <Initial name={m.name} size={26} />
                  <span className="min-w-0 flex-1">
                    <span className="block text-[13.5px]">{m.name}</span>
                    <span className="block truncate font-mono text-[11px] text-fg-3">{m.email}</span>
                  </span>
                </label>
              ))}
            </div>
            {picked.length > 1 && (
              <Field label={t('rooms.groupName')} hint={t('rooms.groupNameHint')}>
                <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t('rooms.groupNamePlaceholder')} maxLength={80} />
              </Field>
            )}
            {picked.length <= 1 && <p className="text-[12.5px] text-fg-3">{t('rooms.pickHint')}</p>}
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
            <Checkbox checked={picked.includes(m.user_id)} onChange={() => setPicked((p) => (p.includes(m.user_id) ? p.filter((x) => x !== m.user_id) : [...p, m.user_id]))} />
            <Initial name={m.name} size={26} />
            <span className="text-[13.5px]">{m.name}</span>
          </label>
        ))}
      </div>
      <ErrorText error={add.error} />
    </Modal>
  )
}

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
  const scroller = useRef<HTMLDivElement>(null)
  const stick = useRef(true)
  const read = useRef(0)
  const d = room.data
  const messages = useMemo(() => [...older, ...(d?.messages ?? [])], [older, d])
  const hasMore = moreOlder ?? d?.has_more ?? false

  useEffect(() => {
    const el = scroller.current
    if (el && stick.current) el.scrollTop = el.scrollHeight
  }, [messages])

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
  const leave = useMutation({
    mutationFn: () => del(`/api/rooms/${id}/members/me`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      nav('/chat')
    },
  })

  if (room.error) return <div className="flex-1 p-8"><ErrorText error={room.error} /></div>
  const kindLabel = d ? (d.kind === 'team' ? t('rooms.kindTeam', { n: d.members.length }) : d.kind === 'group' ? t('rooms.kindGroup', { n: d.members.length }) : t('rooms.kindDirect')) : ''

  return (
    <>
      <div className="flex min-w-0 flex-1 flex-col border-r border-line">
        <div className="flex h-[60px] shrink-0 items-center justify-between border-b border-line px-6">
          <div className="min-w-0">
            <div className="flex items-center gap-2 text-[15px] font-semibold">
              {d?.kind === 'team' && <Hash size={15} className="text-fg-2" />}
              {d?.kind === 'group' && <Users size={15} className="text-fg-2" />}
              <span className="truncate">{d?.title}</span>
              {d?.kind === 'group' && (
                <button title={t('rooms.rename')} className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => {
                  const n = prompt(t('rooms.renamePrompt'), d.name)
                  if (n !== null) rename.mutate(n)
                }}>
                  <Pencil size={13} />
                </button>
              )}
            </div>
            <div className="truncate font-mono text-[11.5px] text-fg-3">{kindLabel}</div>
          </div>
        </div>
        <div
          ref={scroller}
          onScroll={(e) => {
            const el = e.currentTarget
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80
          }}
          className="flex-1 overflow-y-auto px-6 py-5"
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
              const head = newDay || !prev || prev.user_id !== m.user_id || new Date(m.created_at).getTime() - new Date(prev.created_at).getTime() > 5 * 60_000
              return (
                <Fragment key={m.id}>
                  {newDay && (
                    <div className="my-3 flex items-center gap-3 font-mono text-[11px] text-fg-3">
                      <span className="h-px flex-1 bg-line" />
                      {dayLabel(m.created_at)}
                      <span className="h-px flex-1 bg-line" />
                    </div>
                  )}
                  <div className={cx('group flex gap-3', head ? 'mt-4 first:mt-0' : 'mt-1')}>
                    {head ? <Initial name={m.user ?? '?'} size={30} /> : <span className="w-[30px] shrink-0 pt-0.5 text-right font-mono text-[10px] text-fg-3 opacity-0 group-hover:opacity-100">{time(m.created_at)}</span>}
                    <div className="min-w-0 flex-1">
                      {head && (
                        <div className="mb-0.5 flex items-baseline gap-2">
                          <span className="text-[13.5px] font-semibold">{m.user ?? t('rooms.formerMember')}</span>
                          {m.user_id === me.id && <span className="font-mono text-[11px] text-fg-3">{t('rooms.you')}</span>}
                          <span className="font-mono text-[11px] text-fg-3">{time(m.created_at)}</span>
                        </div>
                      )}
                      <p className="text-[14px] leading-relaxed break-words whitespace-pre-wrap">{m.body}</p>
                    </div>
                  </div>
                </Fragment>
              )
            })}
          </div>
        </div>
        {d && <RoomComposer room={d} onSent={() => (stick.current = true)} />}
      </div>
      <aside className="flex w-[270px] shrink-0 flex-col">
        <div className="flex h-[60px] shrink-0 items-center justify-between border-b border-line px-4">
          <span className="label-caps">{t('rooms.members')}</span>
          <span className="font-mono text-[11px] text-fg-3">{d?.members.length}</span>
        </div>
        <div className="flex-1 overflow-y-auto py-2">
          {d?.members.map((m) => (
            <div key={m.user_id} className="flex items-center gap-3 px-4 py-1.5">
              <Initial name={m.name} size={26} />
              <span className="min-w-0 flex-1 truncate text-[13px]">{m.name}</span>
              {m.user_id === me.id && <span className="font-mono text-[11px] text-fg-3">{t('rooms.you')}</span>}
              {m.role === 'maintainer' && <Tag>{t('role.maintainer')}</Tag>}
            </div>
          ))}
        </div>
        {d?.kind === 'team' && <p className="border-t border-line p-4 text-[12.5px] leading-relaxed text-fg-3">{t('rooms.teamNote', { team: d.title })}</p>}
        {d?.kind === 'group' && (
          <div className="flex flex-col gap-1 border-t border-line p-3">
            <Button variant="ghost" icon={<UserPlus size={14} />} className="justify-start" onClick={() => setAdding(true)}>
              {t('rooms.addPeople')}
            </Button>
            <Button variant="ghost" icon={<LogOut size={14} />} className="justify-start !text-err" disabled={leave.isPending} onClick={() => confirm(t('rooms.leaveConfirm')) && leave.mutate()}>
              {t('rooms.leave')}
            </Button>
            <ErrorText error={leave.error ?? rename.error} />
          </div>
        )}
      </aside>
      {adding && d && <AddPeople room={d} onClose={() => setAdding(false)} />}
    </>
  )
}

function RoomComposer({ room, onSent }: { room: RoomDetail; onSent: () => void }) {
  const qc = useQueryClient()
  const { org } = useOrg()
  const [text, setText] = useState('')
  const ta = useRef<HTMLTextAreaElement>(null)
  const send = useMutation({
    mutationFn: (body: string) => post<RoomMessage>(`/api/rooms/${room.id}/messages`, { body }),
    onSuccess: (m) => {
      setText('')
      onSent()
      qc.setQueryData<RoomDetail>(['room', room.id], (d) => (d && !d.messages.some((x) => x.id === m.id) ? { ...d, messages: [...d.messages, m] } : d))
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
    },
  })
  useEffect(() => ta.current?.focus(), [room.id])
  const submit = () => {
    if (text.trim() && !send.isPending) send.mutate(text)
  }
  const placeholder = room.kind === 'team' ? t('rooms.messageTeam', { name: room.title }) : t('chat.message', { name: room.title })
  return (
    <div className="px-6 pt-3 pb-6">
      <div className="mx-auto max-w-[760px] rounded-ui border border-line-strong bg-surface p-3">
        <textarea
          ref={ta}
          rows={Math.min(8, Math.max(1, text.split('\n').length))}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault()
              submit()
            }
          }}
          placeholder={placeholder}
          className="w-full resize-none bg-transparent text-[14px] outline-none placeholder:text-fg-3"
        />
        <div className="mt-2 flex items-center justify-between">
          <span className="font-mono text-[11px] text-fg-3">{t('rooms.enterHint')}</span>
          <button disabled={!text.trim() || send.isPending} onClick={submit} className="flex size-[30px] cursor-pointer items-center justify-center rounded-ui bg-ink text-on-ink disabled:opacity-40">
            <ArrowUp size={15} />
          </button>
        </div>
        <ErrorText error={send.error} />
      </div>
    </div>
  )
}

/** One line in the chat list. */
export function ListRow({ active, avatar, title, time, sub, dot, unread, onClick }: { active: boolean; avatar: React.ReactNode; title: string; time: string; sub: string; dot?: React.ReactNode; unread?: number; onClick: () => void }) {
  return (
    <button onClick={onClick} className={cx('flex w-full cursor-pointer gap-3 border-b border-line px-4 py-3 text-left', active ? 'bg-surface' : 'hover:bg-surface/50')}>
      {avatar}
      <span className="min-w-0 flex-1">
        <span className="flex items-center justify-between gap-2">
          <span className={cx('truncate text-[14px]', unread ? 'font-semibold' : 'font-medium')}>{title}</span>
          <span className="shrink-0 font-mono text-[11px] text-fg-3">{time}</span>
        </span>
        <span className="mt-0.5 flex items-center gap-1.5 text-[12.5px]">
          {dot}
          <span className={cx('min-w-0 flex-1 truncate', unread ? 'text-fg' : 'text-fg-2')}>{sub}</span>
          {!!unread && <span className="shrink-0 rounded-full bg-ink px-1.5 font-mono text-[10.5px] leading-[17px] font-medium text-on-ink">{unread}</span>}
        </span>
      </span>
    </button>
  )
}

export { clock }
