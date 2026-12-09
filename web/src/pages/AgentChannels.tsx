import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Ellipsis, Hash, Plus, Send, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { api, del, patch, post, type Agent } from '../api'
import { Button, Copyable, ErrorText, Field, Input, Modal, Panel, Segmented, Toggle, cx } from '../components/ui'
import { ago } from '../format'
import { t, tr } from '../i18n'

type Kind = 'telegram' | 'slack'

interface Channel {
  id: string
  kind: Kind
  name: string
  allowed: string[]
  groups: boolean
  enabled: boolean
  status: string | null
  last_error: string | null
  last_event_at: string | null
  conversations: number
  request_url: string | null
}

interface Refused {
  channel_id: string
  user_key: string
  display: string
  at: string
}

const split = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean)

const KindIcon = ({ kind }: { kind: Kind }) => (
  <span className="flex size-[30px] shrink-0 items-center justify-center rounded-[6px] border border-line-strong">{kind === 'telegram' ? <Send size={15} /> : <Hash size={15} />}</span>
)

/** The Channels tab: Telegram and Slack bots that talk to the agent. */
export function ChannelsTab({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const key = ['channels', agent.id]
  const q = useQuery({ queryKey: key, queryFn: () => api<{ channels: Channel[]; refused: Refused[] }>(`/api/agents/${agent.id}/channels`), refetchInterval: 10000 })
  const [editing, setEditing] = useState<Channel | 'new' | null>(null)
  const [created, setCreated] = useState<{ name: string; request_url: string | null } | null>(null)
  const done = () => qc.invalidateQueries({ queryKey: key })
  const toggle = useMutation({ mutationFn: (c: Channel) => patch(`/api/agents/${agent.id}/channels/${c.id}`, { enabled: !c.enabled }), onSettled: done })
  const allow = useMutation({ mutationFn: (r: Refused) => post(`/api/agents/${agent.id}/channels/${r.channel_id}/allow`, { user_key: r.user_key }), onSettled: done })
  const dismiss = useMutation({ mutationFn: (r: Refused) => post(`/api/agents/${agent.id}/channels/${r.channel_id}/dismiss`, { user_key: r.user_key }), onSettled: done })
  const channels = q.data?.channels ?? []
  const refused = q.data?.refused ?? []
  const byId = Object.fromEntries(channels.map((c) => [c.id, c]))
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
      <div className="flex flex-col gap-6">
        <Panel title={t('channels.title')}>
          {channels.map((c) => (
            <div key={c.id} className="flex items-center gap-3 border-b border-line px-4 py-3">
              <KindIcon kind={c.kind} />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13.5px] font-medium">{c.name}</p>
                <p className="truncate text-[12px] text-fg-3">{describe(c)}</p>
              </div>
              <span className="flex w-[130px] shrink-0 items-center gap-1.5 font-mono text-[11px] text-fg-2" title={c.last_error ?? undefined}>
                <span className={cx('size-[7px] rounded-full', !c.enabled ? 'bg-fg-3' : c.status === 'connected' ? 'bg-ok' : c.status === 'error' ? 'bg-err' : 'bg-warn')} />
                {!c.enabled ? t('channels.off') : `${tr('channels.status', c.status ?? 'starting')}${c.last_event_at ? ` · ${ago(c.last_event_at)}` : ''}`}
              </span>
              <Toggle checked={c.enabled} onChange={() => toggle.mutate(c)} />
              <ChannelMenu agent={agent} channel={c} onEdit={() => setEditing(c)} />
            </div>
          ))}
          {channels.some((c) => c.enabled && c.status === 'error' && c.last_error) && (
            <div className="border-b border-line px-4 py-2.5">
              {channels.filter((c) => c.enabled && c.status === 'error' && c.last_error).map((c) => (
                <p key={c.id} className="font-mono text-[12px] text-err">{c.name}: {c.last_error}</p>
              ))}
            </div>
          )}
          <div className="flex items-center justify-between px-4 py-2.5">
            <button type="button" onClick={() => setEditing('new')} className="flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
              <Plus size={14} /> {t('channels.add')}
            </button>
            <span className="font-mono text-[11px] text-fg-3">Telegram · Slack</span>
          </div>
        </Panel>
        {refused.length > 0 && (
          <Panel title={t('channels.refused')}>
            {refused.map((r) => (
              <div key={r.channel_id + r.user_key} className="flex items-center gap-3 border-b border-line px-4 py-3 last:border-b-0">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[13px]">{r.display}</p>
                  <p className="truncate text-[12px] text-fg-3">{t('channels.refusedSub', { kind: byId[r.channel_id]?.kind === 'slack' ? 'Slack' : 'Telegram', id: r.user_key, bot: byId[r.channel_id]?.name ?? '', when: ago(r.at) })}</p>
                </div>
                <Button size="sm" disabled={allow.isPending} onClick={() => allow.mutate(r)}>
                  {t('channels.allow')}
                </Button>
                <button type="button" title={t('channels.dismiss')} className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => dismiss.mutate(r)}>
                  <X size={15} />
                </button>
              </div>
            ))}
          </Panel>
        )}
      </div>
      <Panel title={t('channels.how')} bodyClass="flex flex-col gap-3 px-4 py-4 text-[12.5px] leading-relaxed text-fg-2">
        <p>{t('channels.how1')}</p>
        <p className="font-mono text-[11.5px] text-fg-3">{t('channels.commands')}</p>
        <p>{t('channels.how2')}</p>
      </Panel>
      {editing && (
        <ChannelModal
          agent={agent}
          channel={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onCreated={(r) => {
            setEditing(null)
            if (r.request_url) setCreated(r)
          }}
        />
      )}
      {created && (
        <Modal title={t('channels.slackNext')} subtitle={t('channels.slackNextSub', { name: created.name })} onClose={() => setCreated(null)} footer={<Button variant="primary" onClick={() => setCreated(null)}>{t('common.done')}</Button>}>
          <Field label={t('channels.requestUrl')}>
            <Copyable value={created.request_url!} />
          </Field>
          <p className="text-[12.5px] leading-relaxed text-fg-3">{t('channels.slackSetup')}</p>
        </Modal>
      )}
    </div>
  )
}

function describe(c: Channel) {
  const who =
    c.allowed.length > 0
      ? c.allowed.length === 1
        ? t('channels.onePerson')
        : t('channels.people', { n: c.allowed.length })
      : c.kind === 'slack'
        ? t('channels.anyoneSlack')
        : t('channels.nobody')
  const where = c.kind === 'telegram' ? (c.groups ? t('channels.tgGroups') : t('channels.tgPrivate')) : c.groups ? t('channels.slackMentions') : t('channels.slackDms')
  return `${c.kind === 'telegram' ? 'Telegram' : 'Slack'} · ${where} · ${who}`
}

function ChannelMenu({ agent, channel, onEdit }: { agent: Agent; channel: Channel; onEdit: () => void }) {
  const qc = useQueryClient()
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const h = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false)
    window.addEventListener('mousedown', h)
    return () => window.removeEventListener('mousedown', h)
  }, [open])
  const remove = useMutation({ mutationFn: () => del(`/api/agents/${agent.id}/channels/${channel.id}`), onSettled: () => qc.invalidateQueries({ queryKey: ['channels', agent.id] }) })
  const item = 'block w-full cursor-pointer px-3 py-1.5 text-left text-[13px] hover:bg-line/50'
  return (
    <div ref={ref} className="relative">
      <button type="button" onClick={() => setOpen(!open)} className="cursor-pointer text-fg-3 hover:text-fg">
        <Ellipsis size={16} />
      </button>
      {open && (
        <div className="absolute top-6 right-0 z-20 w-[170px] rounded-ui border border-line-strong bg-surface py-1 shadow-xl">
          <button type="button" className={item} onClick={() => (setOpen(false), onEdit())}>
            {t('common.edit')}
          </button>
          {channel.request_url && (
            <button type="button" className={item} onClick={() => (setOpen(false), navigator.clipboard?.writeText(channel.request_url!))}>
              {t('channels.copyUrl')}
            </button>
          )}
          <button type="button" className={cx(item, 'text-err')} onClick={() => (setOpen(false), confirm(t('channels.deleteConfirm', { name: channel.name })) && remove.mutate())}>
            {t('common.delete')}
          </button>
        </div>
      )}
    </div>
  )
}

function ChannelModal({ agent, channel, onClose, onCreated }: { agent: Agent; channel: Channel | null; onClose: () => void; onCreated: (r: { name: string; request_url: string | null }) => void }) {
  const qc = useQueryClient()
  const [f, setF] = useState({
    kind: channel?.kind ?? ('telegram' as Kind),
    token: '',
    secret: '',
    allowed: channel?.allowed.join(', ') ?? '',
    groups: channel?.groups ?? true,
  })
  const save = useMutation({
    mutationFn: () => {
      const body = { kind: f.kind, bot_token: f.token.trim() || undefined, signing_secret: f.secret.trim() || undefined, allowed: split(f.allowed), groups: f.groups }
      return channel ? patch(`/api/agents/${agent.id}/channels/${channel.id}`, body) : post<{ name: string; request_url: string | null }>(`/api/agents/${agent.id}/channels`, body)
    },
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['channels', agent.id] })
      if (channel) onClose()
      else onCreated(r as { name: string; request_url: string | null })
    },
  })
  const tg = f.kind === 'telegram'
  const ready = channel ? true : f.token.trim() && (tg || f.secret.trim())
  return (
    <Modal
      title={channel ? t('channels.edit') : t('channels.add')}
      subtitle={t('channels.modalSub', { name: agent.name })}
      onClose={onClose}
      width={600}
      footer={
        <>
          <ErrorText error={save.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!ready || save.isPending} onClick={() => save.mutate()}>
            {save.isPending ? t('channels.checking') : channel ? t('common.save') : t('channels.add')}
          </Button>
        </>
      }
    >
      {!channel && (
        <Field label={t('channels.service')}>
          <Segmented value={f.kind} onChange={(kind) => setF({ ...f, kind })} options={[{ id: 'telegram', label: 'Telegram' }, { id: 'slack', label: 'Slack' }]} className="self-start" />
        </Field>
      )}
      <Field label={t('channels.token')} hint={channel ? t('channels.keepToken') : tg ? t('channels.tokenHintTg') : t('channels.tokenHintSlack')}>
        <Input mono autoFocus type="password" value={f.token} placeholder={tg ? '8124432210:AAH…' : 'xoxb-…'} onChange={(e) => setF({ ...f, token: e.target.value })} />
      </Field>
      {!tg && (
        <Field label={t('channels.signingSecret')} hint={channel ? t('channels.keepToken') : t('channels.signingHint')}>
          <Input mono type="password" value={f.secret} onChange={(e) => setF({ ...f, secret: e.target.value })} />
        </Field>
      )}
      <Field label={t('channels.allowed')} hint={tg ? t('channels.allowedHintTg') : t('channels.allowedHintSlack')}>
        <Input mono value={f.allowed} placeholder={tg ? '518274113, @yuchan' : 'U024BE7LH'} onChange={(e) => setF({ ...f, allowed: e.target.value })} />
      </Field>
      <div className="flex items-center justify-between gap-4">
        <div>
          <p className="text-[14px]">{tg ? t('channels.groups') : t('channels.mentions')}</p>
          <p className="text-[12.5px] text-fg-3">{tg ? t('channels.groupsSub') : t('channels.mentionsSub')}</p>
        </div>
        <Toggle checked={f.groups} onChange={(groups) => setF({ ...f, groups })} />
      </div>
    </Modal>
  )
}
