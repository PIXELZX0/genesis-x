import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Forward as ForwardIcon } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, post, type Agent } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { RoomAvatar } from '../pages/ChatRooms'
import { useRooms } from '../rooms'
import { AgentCharacter } from './Character'
import { Button, ErrorText, Field, Input, Modal, SearchBox, cx } from './ui'

/** What a reply quotes, or a forwarded message, as the server puts it in front of a message. */
export type Framing = { kind: 'reply'; message: number; from: string; text: string } | { kind: 'forwarded'; from: string; at: string; text: string }

const unattr = (s: string) => s.replace(/&quot;/g, '"')

export function parseFraming(text: string): Framing | null {
  let m = /^<reply_to message="(\d+)" from="([^"]*)">\n([\s\S]*)\n<\/reply_to>\s*$/.exec(text)
  if (m) return { kind: 'reply', message: Number(m[1]), from: unattr(m[2]), text: m[3] }
  m = /^<forwarded from="([^"]*)" at="([^"]*)">\n([\s\S]*)\n<\/forwarded>\s*$/.exec(text)
  if (m) return { kind: 'forwarded', from: unattr(m[1]), at: m[2], text: m[3] }
  return null
}

/** Who wrote a message, as the server puts it in front of it (`runtime::message`): another agent, or the agent itself from another of its sessions. */
export type Sender = { kind: 'agent'; from: string; conversation: string; hops: number } | { kind: 'sent'; session: string; sessionKind: string; title: string }

export function parseSender(text: string): Sender | null {
  let m = /^<agent_message from="([^"]*)" conversation="([^"]*)" hops="(\d+)">$/.exec(text)
  if (m) return { kind: 'agent', from: m[1], conversation: m[2], hops: Number(m[3]) }
  m = /^<sent_from session="([^"]*)" kind="([^"]*)" title="([^"]*)"(?: conversation="[^"]*")?>$/.exec(text)
  if (m) return { kind: 'sent', session: m[1], sessionKind: m[2], title: m[3] }
  return null
}

/** What the agent is told when /new starts a session (greet the person): never shown. */
export const isSessionStart = (text: string) => text.startsWith('<session_start>')

/** Scrolls to a message of the conversation on the page, and marks it for a moment. */
export function showMessage(id: number | string) {
  const el = document.getElementById(`msg-${id}`)
  if (!el) return false
  el.scrollIntoView({ block: 'center', behavior: 'smooth' })
  el.classList.add('msg-flash')
  setTimeout(() => el.classList.remove('msg-flash'), 1200)
  return true
}

/** A quoted message: who wrote it and how it starts, behind a bar on the left. */
export function QuoteCard({ who, text, onInk, onClick, className }: { who: string; text: string; onInk?: boolean; onClick?: () => void; className?: string }) {
  const Tag = onClick ? 'button' : 'div'
  return (
    <Tag
      type={onClick ? 'button' : undefined}
      onClick={onClick}
      className={cx(
        'block w-full min-w-0 rounded-[4px] border-l-2 px-2.5 py-1.5 text-left',
        onInk ? 'border-on-ink/40 bg-on-ink/[0.07]' : 'border-line-strong bg-sunken',
        onClick && 'cursor-pointer',
        className,
      )}
    >
      <span className={cx('block truncate text-[12px] font-semibold', onInk ? 'text-on-ink/80' : 'text-fg-2')}>{who}</span>
      <span className={cx('line-clamp-2 text-[12.5px] leading-snug break-words whitespace-pre-wrap', onInk ? 'text-on-ink/70' : 'text-fg-3')}>{text}</span>
    </Tag>
  )
}

/** A forwarded message inside another: who wrote it, then all of it. */
export function ForwardedBlock({ from, text, onInk }: { from: string; text: string; onInk?: boolean }) {
  return (
    <div className={cx('rounded-[4px] border-l-2 px-2.5 py-1.5', onInk ? 'border-on-ink/40' : 'border-line-strong')}>
      <span className={cx('mb-1 flex items-center gap-1.5 font-mono text-[11px]', onInk ? 'text-on-ink/70' : 'text-fg-3')}>
        <ForwardIcon size={12} /> {t('chat.forwardedFrom', { name: from })}
      </span>
      <div className={cx('text-[14px] leading-relaxed break-words whitespace-pre-wrap', onInk ? 'text-on-ink' : 'text-fg-2')}>{text}</div>
    </div>
  )
}

export type ForwardSource = { message: number } | { room_message: number }

type Target = { kind: 'agent'; id: string } | { kind: 'room'; id: string }

/** Send a copy of a message to an agent (your conversation with it) or to a chat. */
export function ForwardModal({ source, preview, onClose }: { source: ForwardSource; preview: { who: string; text: string }; onClose: () => void }) {
  const { org } = useOrg()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [q, setQ] = useState('')
  const [to, setTo] = useState<Target | null>(null)
  const [comment, setComment] = useState('')
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const rooms = useRooms()
  const ql = q.toLowerCase()
  const agentList = (agents.data ?? []).filter((a) => a.vms.length > 0 && a.name.toLowerCase().includes(ql))
  const roomList = (rooms.data ?? []).filter((r) => (r.title + r.members.map((m) => m.name).join(' ')).toLowerCase().includes(ql))
  const send = useMutation({
    mutationFn: () => post<{ session?: string; room?: string }>('/api/forward', { ...source, ...(to!.kind === 'agent' ? { to_agent: to!.id } : { to_room: to!.id }), comment }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['sessions-org'] })
      qc.invalidateQueries({ queryKey: ['rooms', org.id] })
      if (r.room) qc.invalidateQueries({ queryKey: ['room', r.room] })
      onClose()
      nav(r.room ? `/chat/room/${r.room}` : `/chat/${r.session}`)
    },
  })
  const row = (key: string, target: Target, avatar: React.ReactNode, title: string, sub: string) => {
    const on = to?.kind === target.kind && to.id === target.id
    return (
      <button key={key} type="button" onClick={() => setTo(target)} className={cx('flex w-full cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5 text-left', on ? 'bg-raised' : 'hover:bg-raised/60')}>
        {avatar}
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13.5px]">{title}</span>
          <span className="block truncate font-mono text-[11px] text-fg-3">{sub}</span>
        </span>
        {on ? (
          <span className="flex size-4 items-center justify-center rounded-full bg-ink text-on-ink">
            <Check size={11} strokeWidth={3} />
          </span>
        ) : (
          <span className="size-4 rounded-full border border-line-strong" />
        )}
      </button>
    )
  }
  const roomSub = (kind: string, n: number) => (kind === 'team' ? t('rooms.kindTeam', { n }) : kind === 'group' ? t('rooms.kindGroup', { n }) : t('rooms.kindDirect'))
  return (
    <Modal
      title={t('forward.title')}
      subtitle={t('forward.subtitle')}
      onClose={onClose}
      width={480}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" icon={<ForwardIcon size={14} />} disabled={!to || send.isPending} onClick={() => send.mutate()}>
            {t('forward.send')}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <QuoteCard who={preview.who} text={preview.text} />
        <SearchBox value={q} onChange={setQ} placeholder={t('forward.search')} />
        <div className="-mx-2 flex max-h-[280px] flex-col gap-0.5 overflow-y-auto">
          {agentList.length > 0 && <p className="label-caps px-2 pt-1 pb-0.5 !text-[10.5px]">{t('rooms.agents')}</p>}
          {agentList.map((a) => row(`a${a.id}`, { kind: 'agent', id: a.id }, <AgentCharacter id={a.id} size={28} />, a.name, t('forward.yourConversation')))}
          {roomList.length > 0 && <p className="label-caps px-2 pt-2 pb-0.5 !text-[10.5px]">{t('forward.chats')}</p>}
          {roomList.map((r) => row(`r${r.id}`, { kind: 'room', id: r.id }, <RoomAvatar room={r} />, r.title, roomSub(r.kind, r.members.length)))}
          {agents.data && rooms.data && agentList.length + roomList.length === 0 && <p className="px-2 py-2 text-[13px] text-fg-3">{t('common.tryOtherSearch')}</p>}
        </div>
        <Field label={t('forward.comment')} hint={to?.kind === 'agent' ? t('forward.agentHint') : undefined}>
          <Input value={comment} onChange={(e) => setComment(e.target.value)} placeholder={t('forward.commentPlaceholder')} />
        </Field>
        <ErrorText error={send.error} />
      </div>
    </Modal>
  )
}

