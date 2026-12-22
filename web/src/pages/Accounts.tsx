import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { AtSign, Plus, Unlink } from 'lucide-react'
import { useState } from 'react'
import { api, post, type Agent } from '../api'
import { AgentCharacter } from '../components/Character'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, Field, PageHeader, Panel, SearchBox, Segmented, Select } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { ChannelErrors, ChannelModal, ChannelRow, RefusedPanel, SlackNext, type Available, type Channel, type Refused } from './AgentAccounts'

/** The organization's accounts in one place: add them, and attach each to the agent that answers on it. */
export default function Accounts() {
  const { org } = useOrg()
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState('all')
  const [editing, setEditing] = useState<Channel | 'new' | null>(null)
  const [created, setCreated] = useState<{ name: string; request_url: string | null } | null>(null)
  const list = useQuery({ queryKey: ['channels', 'org', org.id], queryFn: () => api<{ channels: Channel[]; refused: Refused[] }>(`/api/orgs/${org.id}/channels`), refetchInterval: 10000 })
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const managed = (agents.data ?? []).filter((a) => a.can_manage)
  const channels = list.data?.channels ?? []
  const unattached = channels.filter((c) => !c.agent).length
  const needle = q.trim().toLowerCase()
  const rows = channels.filter(
    (c) =>
      (filter === 'all' || (filter === 'attached' ? !!c.agent : filter === 'unattached' ? !c.agent : !c.enabled)) &&
      (!needle || [c.name, c.service, c.agent?.name ?? ''].some((s) => s.toLowerCase().includes(needle))),
  )

  return (
    <Page>
      <PageHeader
        title={t('nav.accounts')}
        subtitle={t('channelsPage.subtitle', { org: org.name })}
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setEditing('new')}>
            {t('channels.add')}
          </Button>
        }
      />
      <div className="mt-6 flex flex-wrap items-center justify-between gap-3">
        <SearchBox value={q} onChange={setQ} placeholder={t('channelsPage.search')} className="w-[260px]" />
        <Segmented
          value={filter}
          onChange={setFilter}
          options={[
            { id: 'all', label: t('filter.all') },
            { id: 'attached', label: t('accounts.attached') },
            { id: 'unattached', label: t('accounts.notAttachedFilter') },
            { id: 'off', label: t('channelsPage.off') },
          ]}
        />
      </div>
      <div className="mt-6 flex flex-col gap-6">
        <Panel title={t('channels.title')} action={channels.length > 0 ? <span className="font-mono text-[11px] text-fg-3">{t('accounts.count', { n: channels.length, unattached })}</span> : undefined}>
          {list.error && (
            <div className="px-4 py-3">
              <ErrorText error={list.error} />
            </div>
          )}
          {list.data && rows.length === 0 ? (
            <Empty icon={<AtSign size={28} />} title={channels.length ? t('channelsPage.noMatch') : t('channelsPage.none')}>
              {channels.length ? t('common.tryOtherFilter') : t('channelsPage.noneBody')}
            </Empty>
          ) : (
            <>
              <div aria-hidden className="hidden h-[34px] items-center gap-3 border-b border-line px-4 md:flex">
                <span className="label-caps w-[30px] shrink-0" />
                <span className="label-caps flex-1">{t('channelsPage.colChannel')}</span>
                <span className="label-caps w-[200px] shrink-0">{t('channelsPage.colAgent')}</span>
                <span className="label-caps w-[130px] shrink-0">{t('col.status')}</span>
                <span className="w-[58px] shrink-0" />
              </div>
              {rows.map((c) => (
                <ChannelRow key={c.id} channel={c} canManage={!!c.can_manage} onEdit={() => setEditing(c)} assign={<AssignAgent channel={c} agents={agents.data ?? []} />} />
              ))}
              <ChannelErrors channels={rows} />
            </>
          )}
        </Panel>
        <RefusedPanel refused={list.data?.refused ?? []} channels={channels} />
        <p className="text-[12.5px] leading-relaxed text-fg-3">{t('accounts.note')}</p>
      </div>
      {editing && (
        <AccountEditor
          channel={editing === 'new' ? null : editing}
          agents={managed}
          onClose={() => setEditing(null)}
          onCreated={(r) => {
            setEditing(null)
            if (r.request_url) setCreated(r)
          }}
        />
      )}
      {created && <SlackNext created={created} onClose={() => setCreated(null)} />}
    </Page>
  )
}

/** The agent an account is attached to; someone who may change it can attach it to another agent, or detach it. */
function AssignAgent({ channel: c, agents }: { channel: Channel; agents: Agent[] }) {
  const qc = useQueryClient()
  const assign = useMutation({
    mutationFn: (agent_id: string | null) => post(`/api/channels/${c.id}/assign`, { agent_id }),
    onSettled: () => qc.invalidateQueries({ queryKey: ['channels'] }),
  })
  const targets = agents.filter((a) => a.id === c.agent?.id || c.movable_to?.includes(a.id))
  // A plugin's account stays with an agent that has the plugin.
  const detachable = c.kind !== 'plugin'
  const pick = (id: string) => {
    if (id === (c.agent?.id ?? '')) return
    const to = agents.find((a) => a.id === id)
    if (!to) {
      if (c.agent && confirm(t('accounts.detachConfirm', { name: c.name, agent: c.agent.name }))) assign.mutate(null)
      return
    }
    if (!c.agent || confirm(t('channelsPage.assignConfirm', { channel: c.name, from: c.agent.name, to: to.name }))) assign.mutate(id)
  }
  const hint = c.plugin && targets.length <= 1 ? t('channelsPage.pluginOnly', { plugin: c.plugin.name }) : undefined
  const choices = targets.length + (detachable ? 1 : 0)
  return (
    <div className="w-full shrink-0 md:w-[200px]" title={hint}>
      {c.can_manage && choices > 1 ? (
        <Select aria-label={`${c.name}: ${t('channelsPage.colAgent')}`} value={c.agent?.id ?? ''} disabled={assign.isPending} onChange={(e) => pick(e.target.value)} className={c.agent ? 'md:!h-[30px] md:text-[13px]' : 'md:!h-[30px] text-[13px] text-fg-3'}>
          {detachable && <option value="">{t('accounts.notAttached')}</option>}
          {targets.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name}
            </option>
          ))}
        </Select>
      ) : (
        <span className="flex items-center gap-2 truncate text-[13px] text-fg-2">
          {c.agent ? <AgentCharacter id={c.agent.id} size={20} /> : <Unlink size={14} className="shrink-0 text-fg-3" />}
          <span className="truncate">{c.agent?.name ?? t('accounts.notAttached')}</span>
        </span>
      )}
      {assign.error && <p className="mt-1 line-clamp-2 text-[11.5px] leading-snug text-err">{(assign.error as Error).message}</p>}
    </div>
  )
}

/** Add an account, attached to an agent picked here or to none yet, or edit one with its agent's plugin accounts at hand. */
function AccountEditor({
  channel,
  agents,
  onClose,
  onCreated,
}: {
  channel: Channel | null
  agents: Agent[]
  onClose: () => void
  onCreated: (r: { name: string; request_url: string | null }) => void
}) {
  const { org } = useOrg()
  const [agentId, setAgentId] = useState('')
  const agent = channel ? channel.agent : (agents.find((a) => a.id === agentId) ?? null)
  const of = useQuery({ queryKey: ['channels', agent?.id], queryFn: () => api<{ available: Available[] }>(`/api/agents/${agent!.id}/channels`), enabled: !!agent })
  return (
    <ChannelModal
      agent={agent}
      channel={channel}
      available={agent ? (of.data?.available ?? []) : []}
      onClose={onClose}
      onCreated={onCreated}
      org={org.id}
      picker={
        !channel && (
          <Field label={t('channelsPage.colAgent')} hint={t('channelsPage.agentHint')}>
            <Select value={agentId} onChange={(e) => setAgentId(e.target.value)}>
              <option value="">{t('accounts.notAttachedYet')}</option>
              {agents.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}
                </option>
              ))}
            </Select>
          </Field>
        )
      }
    />
  )
}
