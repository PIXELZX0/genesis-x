import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { Ellipsis, Hash, MessagesSquare, Plus, Send, X } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, del, patch, post, type Agent } from '../api'
import { Button, Copyable, ErrorText, Field, Input, Modal, Panel, Segmented, Toggle, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t, tr } from '../i18n'

export type Kind = 'telegram' | 'slack' | 'plugin'

interface Setting {
  name: string
  set: boolean
  value: string | null
}

export interface Channel {
  id: string
  kind: Kind
  name: string
  /** Telegram, Slack, or the plugin channel's title. */
  service: string
  /** The agent that answers on it; none: nobody answers yet. */
  agent: { id: string; name: string } | null
  created_by?: string | null
  /** For a channel a plugin brings. */
  plugin: { id: string; name: string; channel: string; missing: boolean } | null
  /** A plugin channel that answers anyone when nobody is listed. */
  open: boolean
  settings: Setting[] | null
  allowed: string[]
  groups: boolean
  enabled: boolean
  status: string | null
  last_error: string | null
  last_event_at: string | null
  conversations: number
  request_url: string | null
  /** In the organization's list: whether the person may change it, and the agents it can be attached to. */
  can_manage?: boolean
  movable_to?: string[]
}

/** A setting a plugin channel asks for. */
interface PluginField {
  name: string
  label: string
  required: boolean
  secret: boolean
  placeholder: string | null
  help: string | null
}

/** A channel one of the agent's plugins offers. */
export interface Available {
  plugin_id: string
  plugin: string
  channel: string
  title: string
  description: string
  allowed_hint: string | null
  allowed_placeholder: string | null
  open: boolean
  fields: PluginField[]
}

export interface Refused {
  channel_id: string
  user_key: string
  display: string
  at: string
}

const split = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean)

const KindIcon = ({ kind }: { kind: Kind }) => (
  <span className="flex size-[30px] shrink-0 items-center justify-center rounded-[6px] border border-line-strong">
    {kind === 'telegram' ? <Send size={15} /> : kind === 'slack' ? <Hash size={15} /> : <MessagesSquare size={15} />}
  </span>
)

const availableId = (a: { plugin_id: string; channel: string }) => `plugin:${a.plugin_id}:${a.channel}`

/** Refresh every list of accounts: the agent's and the organization's. */
const refresh = (qc: QueryClient) => qc.invalidateQueries({ queryKey: ['channels'] })

/** The Accounts tab: the Telegram and Slack bots, and accounts from plugins, the agent answers on. */
export function AccountsTab({ agent }: { agent: Agent }) {
  const q = useQuery({ queryKey: ['channels', agent.id], queryFn: () => api<{ channels: Channel[]; available: Available[]; refused: Refused[] }>(`/api/agents/${agent.id}/channels`), refetchInterval: 10000 })
  const [editing, setEditing] = useState<Channel | 'new' | null>(null)
  const [attaching, setAttaching] = useState(false)
  const [created, setCreated] = useState<{ name: string; request_url: string | null } | null>(null)
  const channels = q.data?.channels ?? []
  const refused = q.data?.refused ?? []
  const available = q.data?.available ?? []
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
      <div className="flex flex-col gap-6">
        <Panel title={t('channels.title')}>
          {channels.map((c) => (
            <ChannelRow key={c.id} channel={c} canManage={!!agent.can_manage} onEdit={() => setEditing(c)} />
          ))}
          <ChannelErrors channels={channels} />
          <div className="flex items-center justify-between px-4 py-2.5">
            {agent.can_manage ? (
              <button type="button" onClick={() => setAttaching(true)} className="flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
                <Plus size={14} /> {t('accounts.attach')}
              </button>
            ) : (
              <span />
            )}
            <span className="font-mono text-[11px] text-fg-3" title={t('channels.morePlugins')}>
              {['Telegram', 'Slack', ...available.map((a) => a.title)].join(' · ')}
            </span>
          </div>
        </Panel>
        <RefusedPanel refused={refused} channels={channels} />
      </div>
      <Panel title={t('channels.how')} bodyClass="flex flex-col gap-3 px-4 py-4 text-[12.5px] leading-relaxed text-fg-2">
        <p>{t('channels.how1')}</p>
        <p className="font-mono text-[11.5px] text-fg-3">{t('channels.commands')}</p>
        <p>{t('channels.how2')}</p>
        <p>{t('accounts.how4')}</p>
        <p>{t('channels.how3')}</p>
      </Panel>
      {attaching && (
        <AttachModal
          agent={agent}
          onClose={() => setAttaching(false)}
          onNew={() => {
            setAttaching(false)
            setEditing('new')
          }}
        />
      )}
      {editing && (
        <ChannelModal
          agent={agent}
          channel={editing === 'new' ? null : editing}
          available={available}
          onClose={() => setEditing(null)}
          onCreated={(r) => {
            setEditing(null)
            if (r.request_url) setCreated(r)
          }}
        />
      )}
      {created && <SlackNext created={created} onClose={() => setCreated(null)} />}
    </div>
  )
}

/** Pick an account for `agent`: one attached to no agent, or one another agent answers on (which then moves). */
function AttachModal({ agent, onClose, onNew }: { agent: Agent; onClose: () => void; onNew: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const list = useQuery({ queryKey: ['channels', 'org', org.id], queryFn: () => api<{ channels: Channel[] }>(`/api/orgs/${org.id}/channels`) })
  const options = (list.data?.channels ?? []).filter((c) => c.agent?.id !== agent.id)
  const usable = (c: Channel) => !!c.can_manage && !!c.movable_to?.includes(agent.id)
  const [picked, setPicked] = useState<string | null>(null)
  const choice = options.find((c) => c.id === (picked ?? options.find(usable)?.id))
  const attach = useMutation({
    mutationFn: (c: Channel) => post(`/api/channels/${c.id}/assign`, { agent_id: agent.id }),
    onSuccess: () => {
      refresh(qc)
      onClose()
    },
  })
  const why = (c: Channel) =>
    c.plugin && !c.movable_to?.includes(agent.id)
      ? t('accounts.needsPlugin', { plugin: c.plugin.name, agent: agent.name })
      : !c.can_manage
        ? t('accounts.notYours')
        : null
  return (
    <Modal
      title={t('accounts.attach')}
      subtitle={t('accounts.attachSub', { name: agent.name })}
      onClose={onClose}
      width={600}
      footer={
        <>
          <button type="button" onClick={onNew} className="mr-auto flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
            <Plus size={14} /> {t('accounts.new')}
          </button>
          <ErrorText error={attach.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!choice || !usable(choice) || attach.isPending} onClick={() => choice && attach.mutate(choice)}>
            {t('accounts.attachButton')}
          </Button>
        </>
      }
    >
      {list.error && <ErrorText error={list.error} />}
      {list.data && options.length === 0 ? (
        <p className="text-[13px] text-fg-2">{t('accounts.noneToAttach')}</p>
      ) : (
        <div className="overflow-hidden rounded-ui border border-line">
          {options.map((c) => {
            const reason = why(c)
            const on = choice?.id === c.id
            return (
              <button
                type="button"
                key={c.id}
                disabled={!!reason}
                onClick={() => setPicked(c.id)}
                title={reason ?? undefined}
                className={cx('flex w-full items-center gap-3 border-b border-line px-4 py-3 text-left last:border-b-0', on && 'bg-raised', reason ? 'cursor-not-allowed opacity-45' : 'cursor-pointer hover:bg-raised')}
              >
                <span className={cx('flex size-4 shrink-0 items-center justify-center rounded-full border', on ? 'border-fg' : 'border-line-strong')}>{on && <span className="size-2 rounded-full bg-fg" />}</span>
                <KindIcon kind={c.kind} />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[13.5px] font-medium">{c.name}</span>
                  <span className="block truncate text-[12px] text-fg-3">
                    {reason ?? (c.agent ? t('accounts.movesFrom', { service: c.service, from: c.agent.name, to: agent.name }) : `${c.service} · ${t('accounts.statusUnattached')}`)}
                  </span>
                </span>
                {c.agent && <span className="shrink-0 rounded-[4px] border border-line-strong px-1.5 py-0.5 font-mono text-[11px] text-fg-2">{c.agent.name}</span>}
              </button>
            )
          })}
        </div>
      )}
      <p className="text-[12px] leading-relaxed text-fg-3">{t('accounts.moveNote')}</p>
    </Modal>
  )
}

/** What to do next after adding a Slack channel: paste its request URL in the Slack app. */
export function SlackNext({ created, onClose }: { created: { name: string; request_url: string | null }; onClose: () => void }) {
  return (
    <Modal title={t('channels.slackNext')} subtitle={t('channels.slackNextSub', { name: created.name })} onClose={onClose} footer={<Button variant="primary" onClick={onClose}>{t('common.done')}</Button>}>
      <Field label={t('channels.requestUrl')}>
        <Copyable value={created.request_url!} />
      </Field>
      <p className="text-[12.5px] leading-relaxed text-fg-3">{t('channels.slackSetup')}</p>
    </Modal>
  )
}

/** One account: what it is, its status, on or off, and its menu. `assign` goes between the name and the status. */
export function ChannelRow({ channel: c, canManage, onEdit, assign }: { channel: Channel; canManage: boolean; onEdit: () => void; assign?: ReactNode }) {
  const qc = useQueryClient()
  const toggle = useMutation({ mutationFn: () => patch(`/api/channels/${c.id}`, { enabled: !c.enabled }), onSettled: () => refresh(qc) })
  return (
    <div className="flex items-center gap-3 border-b border-line px-4 py-3">
      <KindIcon kind={c.kind} />
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13.5px] font-medium">{c.name}</p>
        <p className="truncate text-[12px] text-fg-3">{describe(c)}</p>
      </div>
      {assign}
      <span className="flex w-[130px] shrink-0 items-center gap-1.5 font-mono text-[11px] text-fg-2" title={c.last_error ?? undefined}>
        <span className={cx('size-[7px] rounded-full', !c.enabled || !c.agent ? 'bg-fg-3' : c.status === 'connected' ? 'bg-ok' : c.status === 'error' ? 'bg-err' : 'bg-warn')} />
        {!c.enabled ? t('channels.off') : !c.agent ? t('accounts.statusUnattached') : `${tr('channels.status', c.status ?? 'starting')}${c.last_event_at ? ` · ${ago(c.last_event_at)}` : ''}`}
      </span>
      <Toggle checked={c.enabled} disabled={!canManage} onChange={() => toggle.mutate()} />
      {canManage ? <ChannelMenu channel={c} onEdit={onEdit} /> : <span className="w-4" />}
    </div>
  )
}

/** The errors of accounts that are on and failing. */
export function ChannelErrors({ channels }: { channels: Channel[] }) {
  const failing = channels.filter((c) => c.enabled && c.agent && c.status === 'error' && c.last_error)
  if (failing.length === 0) return null
  return (
    <div className="border-b border-line px-4 py-2.5">
      {failing.map((c) => (
        <p key={c.id} className="font-mono text-[12px] text-err">
          {c.name}: {c.last_error}
        </p>
      ))}
    </div>
  )
}

/** People who wrote to an account but are not on its list, to allow or dismiss. */
export function RefusedPanel({ refused, channels }: { refused: Refused[]; channels: Channel[] }) {
  const qc = useQueryClient()
  const byId = Object.fromEntries(channels.map((c) => [c.id, c]))
  const url = (r: Refused, what: string) => `/api/channels/${r.channel_id}/${what}`
  const allow = useMutation({ mutationFn: (r: Refused) => post(url(r, 'allow'), { user_key: r.user_key }), onSettled: () => refresh(qc) })
  const dismiss = useMutation({ mutationFn: (r: Refused) => post(url(r, 'dismiss'), { user_key: r.user_key }), onSettled: () => refresh(qc) })
  const shown = refused.filter((r) => byId[r.channel_id])
  if (shown.length === 0) return null
  return (
    <Panel title={t('channels.refused')}>
      {shown.map((r) => {
        const c = byId[r.channel_id]
        return (
          <div key={r.channel_id + r.user_key} className="flex items-center gap-3 border-b border-line px-4 py-3 last:border-b-0">
            <div className="min-w-0 flex-1">
              <p className="truncate text-[13px]">{r.display}</p>
              <p className="truncate text-[12px] text-fg-3">{t('channels.refusedSub', { kind: c.service, id: r.user_key, bot: c.name, when: ago(r.at) })}</p>
            </div>
            {c.can_manage !== false && (
              <>
                <Button size="sm" disabled={allow.isPending} onClick={() => allow.mutate(r)}>
                  {t('channels.allow')}
                </Button>
                <button type="button" title={t('channels.dismiss')} className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => dismiss.mutate(r)}>
                  <X size={15} />
                </button>
              </>
            )}
          </div>
        )
      })}
    </Panel>
  )
}

function describe(c: Channel) {
  if (c.plugin?.missing) return t('channels.pluginMissing', { plugin: c.plugin.name, channel: c.plugin.channel })
  const who =
    c.allowed.length > 0
      ? c.allowed.length === 1
        ? t('channels.onePerson')
        : t('channels.people', { n: c.allowed.length })
      : c.kind === 'slack'
        ? t('channels.anyoneSlack')
        : c.open
          ? t('channels.anyone')
          : t('channels.nobody')
  const where =
    c.kind === 'telegram'
      ? c.groups
        ? t('channels.tgGroups')
        : t('channels.tgPrivate')
      : c.kind === 'slack'
        ? c.groups
          ? t('channels.slackMentions')
          : t('channels.slackDms')
        : c.groups
          ? t('channels.pluginGroups')
          : t('channels.tgPrivate')
  return `${c.service}${c.plugin ? ` (${c.plugin.name})` : ''} · ${where} · ${who}`
}

function ChannelMenu({ channel, onEdit }: { channel: Channel; onEdit: () => void }) {
  const qc = useQueryClient()
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const h = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false)
    window.addEventListener('mousedown', h)
    return () => window.removeEventListener('mousedown', h)
  }, [open])
  const remove = useMutation({ mutationFn: () => del(`/api/channels/${channel.id}`), onSettled: () => refresh(qc) })
  const detach = useMutation({ mutationFn: () => post(`/api/channels/${channel.id}/assign`, { agent_id: null }), onError: (e) => alert((e as Error).message), onSettled: () => refresh(qc) })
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
          {channel.agent && channel.kind !== 'plugin' && (
            <button type="button" className={item} onClick={() => (setOpen(false), confirm(t('accounts.detachConfirm', { name: channel.name, agent: channel.agent!.name })) && detach.mutate())}>
              {t('accounts.detach')}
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

/** Add or edit an account of `agent`, or one attached to no agent. `picker`, shown first, lets the
 * person choose the agent; with `org`, the account is added to the organization (with the agent, if any). */
export function ChannelModal({
  agent,
  channel,
  available,
  onClose,
  onCreated,
  picker,
  org,
}: {
  agent: Pick<Agent, 'id' | 'name'> | null
  channel: Channel | null
  available: Available[]
  onClose: () => void
  onCreated: (r: { name: string; request_url: string | null }) => void
  picker?: ReactNode
  org?: string
}) {
  const qc = useQueryClient()
  const [f, setF] = useState({
    // telegram, slack, or plugin:<plugin id>:<channel>
    kind: channel ? (channel.plugin ? availableId({ plugin_id: channel.plugin.id, channel: channel.plugin.channel }) : channel.kind) : 'telegram',
    token: '',
    secret: '',
    allowed: channel?.allowed.join(', ') ?? '',
    groups: channel?.groups ?? true,
    vars: Object.fromEntries((channel?.settings ?? []).map((s) => [s.name, s.value ?? ''])) as Record<string, string>,
  })
  const services = [{ id: 'telegram', label: 'Telegram' }, { id: 'slack', label: 'Slack' }, ...available.map((a) => ({ id: availableId(a), label: a.title }))]
  // Another agent may not have the plugin of the service picked before.
  const kind = channel || services.some((x) => x.id === f.kind) ? f.kind : 'telegram'
  const offer = available.find((a) => availableId(a) === kind)
  const before = Object.fromEntries((channel?.settings ?? []).map((s) => [s.name, s.value ?? '']))
  const save = useMutation({
    mutationFn: () => {
      const common = { allowed: split(f.allowed), groups: f.groups }
      const body = offer
        ? { ...common, kind: 'plugin', plugin_id: offer.plugin_id, channel: offer.channel, vars: Object.fromEntries(Object.entries(f.vars).map(([k, v]) => [k, v.trim()]).filter(([k, v]) => v && v !== before[k])) }
        : { ...common, kind, bot_token: f.token.trim() || undefined, signing_secret: f.secret.trim() || undefined }
      type Created = { name: string; request_url: string | null }
      if (channel) return patch(`/api/channels/${channel.id}`, body)
      if (org) return post<Created>(`/api/orgs/${org}/channels`, { ...body, agent_id: agent?.id ?? null })
      return post<Created>(`/api/agents/${agent!.id}/channels`, body)
    },
    onSuccess: (r) => {
      refresh(qc)
      if (channel) onClose()
      else onCreated(r as { name: string; request_url: string | null })
    },
  })
  const tg = kind === 'telegram'
  const isSet = (name: string) => channel?.settings?.some((s) => s.name === name && s.set) ?? false
  const ready = channel
    ? true
    : offer
      ? offer.fields.every((x) => !x.required || f.vars[x.name]?.trim() || isSet(x.name))
      : f.token.trim() && (tg || f.secret.trim())
  return (
    <Modal
      title={channel ? t('channels.edit') : t('channels.add')}
      subtitle={agent ? t('channels.modalSub', { name: agent.name }) : t('accounts.modalSubNone')}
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
      {picker}
      {!channel && (
        <Field label={t('channels.service')} hint={offer ? t('channels.fromPlugin', { plugin: offer.plugin, description: offer.description }) : undefined}>
          <Segmented value={kind} onChange={(kind) => setF({ ...f, kind })} options={services} className="self-start" />
        </Field>
      )}
      {offer ? (
        offer.fields.map((x, i) => (
          <Field key={x.name} label={x.label} hint={x.secret && isSet(x.name) ? `${x.help ? `${x.help} ` : ''}${t('channels.keepToken')}` : (x.help ?? undefined)}>
            <Input
              mono
              autoFocus={i === 0}
              type={x.secret ? 'password' : 'text'}
              value={f.vars[x.name] ?? ''}
              placeholder={x.placeholder ?? undefined}
              onChange={(e) => setF({ ...f, vars: { ...f.vars, [x.name]: e.target.value } })}
            />
          </Field>
        ))
      ) : channel?.plugin ? (
        <p className="text-[12.5px] text-err">{t('channels.pluginMissing', { plugin: channel.plugin.name, channel: channel.plugin.channel })}</p>
      ) : (
        <>
          <Field label={t('channels.token')} hint={channel ? t('channels.keepToken') : tg ? t('channels.tokenHintTg') : t('channels.tokenHintSlack')}>
            <Input mono autoFocus type="password" value={f.token} placeholder={tg ? '8124432210:AAH…' : 'xoxb-…'} onChange={(e) => setF({ ...f, token: e.target.value })} />
          </Field>
          {!tg && (
            <Field label={t('channels.signingSecret')} hint={channel ? t('channels.keepToken') : t('channels.signingHint')}>
              <Input mono type="password" value={f.secret} onChange={(e) => setF({ ...f, secret: e.target.value })} />
            </Field>
          )}
        </>
      )}
      <Field label={t('channels.allowed')} hint={offer ? (offer.allowed_hint ?? (offer.open ? t('channels.allowedHintOpen') : t('channels.allowedHintPlugin'))) : tg ? t('channels.allowedHintTg') : t('channels.allowedHintSlack')}>
        <Input mono value={f.allowed} placeholder={offer ? (offer.allowed_placeholder ?? undefined) : tg ? '518274113, @yuchan' : 'U024BE7LH'} onChange={(e) => setF({ ...f, allowed: e.target.value })} />
      </Field>
      <div className="flex items-center justify-between gap-4">
        <div>
          <p className="text-[14px]">{offer || tg ? (offer ? t('channels.rooms') : t('channels.groups')) : t('channels.mentions')}</p>
          <p className="text-[12.5px] text-fg-3">{offer || tg ? t('channels.groupsSub') : t('channels.mentionsSub')}</p>
        </div>
        <Toggle checked={f.groups} onChange={(groups) => setF({ ...f, groups })} />
      </div>
    </Modal>
  )
}
