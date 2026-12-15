import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Bot, MessagesSquare, Plus } from 'lucide-react'
import { useState } from 'react'
import { api, post, type Agent } from '../api'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, Field, PageHeader, Panel, SearchBox, Segmented, Select } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { ChannelErrors, ChannelModal, ChannelRow, RefusedPanel, SlackNext, type Available, type Channel, type Refused } from './AgentChannels'

/** The organization's channels in one place, each given to the agent that answers on it. */
export default function Channels() {
  const { org } = useOrg()
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState('all')
  const [editing, setEditing] = useState<Channel | 'new' | null>(null)
  const [created, setCreated] = useState<{ name: string; request_url: string | null } | null>(null)
  const list = useQuery({ queryKey: ['channels', 'org', org.id], queryFn: () => api<{ channels: Channel[]; refused: Refused[] }>(`/api/orgs/${org.id}/channels`), refetchInterval: 10000 })
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const managed = (agents.data ?? []).filter((a) => a.can_manage)
  const channels = list.data?.channels ?? []
  const needle = q.trim().toLowerCase()
  const rows = channels.filter(
    (c) =>
      (filter === 'all' || (filter === 'on' ? c.enabled : !c.enabled)) &&
      (!needle || [c.name, c.service, c.agent.name].some((s) => s.toLowerCase().includes(needle))),
  )

  return (
    <Page>
      <PageHeader
        title={t('nav.channels')}
        subtitle={t('channelsPage.subtitle')}
        actions={
          <Button variant="primary" icon={<Plus size={16} />} disabled={managed.length === 0} title={managed.length === 0 ? t('channelsPage.noAgents') : undefined} onClick={() => setEditing('new')}>
            {t('channels.add')}
          </Button>
        }
      />
      <div className="mt-6 flex items-center justify-between">
        <SearchBox value={q} onChange={setQ} placeholder={t('channelsPage.search')} className="w-[260px]" />
        <Segmented
          value={filter}
          onChange={setFilter}
          options={[
            { id: 'all', label: t('filter.all') },
            { id: 'on', label: t('channelsPage.on') },
            { id: 'off', label: t('channelsPage.off') },
          ]}
        />
      </div>
      <div className="mt-6 flex flex-col gap-6">
        <Panel>
          {list.error && (
            <div className="px-4 py-3">
              <ErrorText error={list.error} />
            </div>
          )}
          {list.data && rows.length === 0 ? (
            <Empty icon={<MessagesSquare size={28} />} title={channels.length ? t('channelsPage.noMatch') : t('channelsPage.none')}>
              {channels.length ? t('common.tryOtherFilter') : t('channelsPage.noneBody')}
            </Empty>
          ) : (
            <>
              <div className="flex h-[34px] items-center gap-3 border-b border-line px-4">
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
      </div>
      {editing && (
        <ChannelEditor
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

/** The agent a channel belongs to; someone who manages it can give the channel to another agent. */
function AssignAgent({ channel: c, agents }: { channel: Channel; agents: Agent[] }) {
  const qc = useQueryClient()
  const assign = useMutation({
    mutationFn: (agent_id: string) => post(`/api/channels/${c.id}/assign`, { agent_id }),
    onSettled: () => qc.invalidateQueries({ queryKey: ['channels'] }),
  })
  const targets = agents.filter((a) => a.id === c.agent.id || c.movable_to?.includes(a.id))
  const pick = (id: string) => {
    const to = agents.find((a) => a.id === id)
    if (!to || id === c.agent.id) return
    if (confirm(t('channelsPage.assignConfirm', { channel: c.name, from: c.agent.name, to: to.name }))) assign.mutate(id)
  }
  const hint = c.plugin && targets.length <= 1 ? t('channelsPage.pluginOnly', { plugin: c.plugin.name }) : undefined
  return (
    <div className="w-[200px] shrink-0" title={hint}>
      {c.can_manage && targets.length > 1 ? (
        <Select value={c.agent.id} disabled={assign.isPending} onChange={(e) => pick(e.target.value)} className="!h-[30px] text-[13px]">
          {targets.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name}
            </option>
          ))}
        </Select>
      ) : (
        <span className="flex items-center gap-2 truncate text-[13px] text-fg-2">
          <Bot size={14} className="shrink-0 text-fg-3" />
          <span className="truncate">{c.agent.name}</span>
        </span>
      )}
      {assign.error && <p className="mt-1 line-clamp-2 text-[11.5px] leading-snug text-err">{(assign.error as Error).message}</p>}
    </div>
  )
}

/** Add a channel for an agent picked here, or edit one with its agent's plugin channels at hand. */
function ChannelEditor({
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
  const [agentId, setAgentId] = useState(channel?.agent.id ?? agents[0]?.id ?? '')
  const agent = channel?.agent ?? agents.find((a) => a.id === agentId) ?? { id: agentId, name: '' }
  const of = useQuery({ queryKey: ['channels', agent.id], queryFn: () => api<{ available: Available[] }>(`/api/agents/${agent.id}/channels`), enabled: !!agent.id })
  return (
    <ChannelModal
      agent={agent}
      channel={channel}
      available={of.data?.available ?? []}
      onClose={onClose}
      onCreated={onCreated}
      picker={
        !channel && (
          <Field label={t('channelsPage.colAgent')} hint={t('channelsPage.agentHint')}>
            <Select value={agentId} onChange={(e) => setAgentId(e.target.value)}>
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
