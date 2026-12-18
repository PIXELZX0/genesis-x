import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Brain, Download, ChevronDown, ChevronRight, MessageCircle, MoreHorizontal, Play, Plus, Search, Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { api, del, patch, post, put, type Agent, type LongTermMemory, type McpServer, type MemoryList, type Perms, type Provider, type SessionSummary, type Vm, type Automation, type MailServer, chatProviders } from '../api'
import { AgentPlugins } from '../components/AgentPlugins'
import { Character, CharacterPicker, ColorPicker } from '../components/Character'
import { ModelSelect } from '../components/NewAgent'
import { kindInfo } from '../providers'
import { NewVmModal, TeamSelect } from '../components/NewVm'
import { NewMailboxModal, useMailHosts } from '../components/MailHosts'
import { Page } from '../components/Page'
import { HARNESS_FORM, HarnessTab } from './AgentHarness'
import { SKILLS_FORM, SkillsTab } from './AgentSkills'
import { AccountsTab } from './AgentAccounts'
import { EvalsTab, ExportModal } from './AgentEvals'
import { MemoryReviewPanels } from './AgentMemoryReview'
import { TOOL_META } from '../components/ToolIcons'
import { AgentBuckets } from '../components/AgentBuckets'
import { AgentVault } from './AgentVault'
import { Button, Checkbox, Copyable, Dot, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Segmented, Select, Status, Tabs, Tag, Td, Textarea, Th, Toggle, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, clock, compact, dateTime, mem, until } from '../format'
import { t, tr } from '../i18n'

type Tab = 'settings' | 'runs' | 'mcp' | 'plugins' | 'memory' | 'skills' | 'harness' | 'schedules' | 'webhooks' | 'accounts' | 'evals' | 'vault'
const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const

export default function AgentDetail() {
  const { id } = useParams()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [tab, setTab] = useState<Tab>('settings')
  const [taskOpen, setTaskOpen] = useState(false)
  const agent = useQuery({ queryKey: ['agent', id], queryFn: () => api<Agent>(`/api/agents/${id}`) })
  const a = agent.data

  const openChat = useMutation({
    mutationFn: () => post<{ id: string }>(`/api/agents/${id}/sessions`),
    onSuccess: (s) => nav(`/chat/${s.id}`),
  })

  if (agent.error) return <Page><ErrorText error={agent.error} /></Page>
  if (!a) return <Page><p className="text-fg-3">{t('app.loading')}</p></Page>

  return (
    <Page>
      <PageHeader
        crumbs={[{ label: t('nav.agents'), onClick: () => nav('/agents') }, { label: a.name }]}
        picture={<Character character={a.character} color={a.character_color} size={52} working={a.status === 'running'} />}
        title={a.name}
        status={<Status status={a.status === 'running' ? 'active' : 'idle'} label={tr('status', a.status === 'running' ? 'active' : 'idle')} />}
        actions={
          <>
            <Button icon={<Play size={15} />} onClick={() => setTaskOpen(true)}>
              {t('agent.runTask')}
            </Button>
            <Button icon={<MessageCircle size={15} />} onClick={() => openChat.mutate()}>
              {t('agent.openChat')}
            </Button>
            {a.can_manage && (tab === 'settings' || tab === 'harness' || tab === 'skills') && (
              <Button variant="primary" type="submit" form={tab === 'settings' ? 'agent-settings' : tab === 'skills' ? SKILLS_FORM : HARNESS_FORM}>
                {t('common.save')}
              </Button>
            )}
          </>
        }
      />
      <div className="mt-6">
        <Tabs
          value={tab}
          onChange={setTab}
          tabs={[
            { id: 'settings', label: t('agent.tab.settings') },
            { id: 'runs', label: t('agent.tab.runs') },
            { id: 'mcp', label: t('agent.tab.mcp') },
            { id: 'plugins', label: t('agent.tab.plugins') },
            { id: 'memory', label: t('agent.tab.memory') },
            { id: 'skills', label: t('agent.tab.skills') },
            { id: 'harness', label: t('agent.tab.harness') },
            { id: 'schedules', label: t('agent.tab.schedules') },
            { id: 'webhooks', label: t('agent.tab.webhooks') },
            { id: 'accounts', label: t('agent.tab.accounts') },
            { id: 'evals', label: t('agent.tab.evals') },
            { id: 'vault', label: t('agent.tab.vault') },
          ]}
        />
      </div>
      <div className="mt-4">
        {tab === 'settings' && <Settings agent={a} onSaved={() => qc.invalidateQueries({ queryKey: ['agent', id] })} />}
        {tab === 'runs' && <Runs agentId={a.id} agentName={a.name} canExport={a.can_manage} />}
        {tab === 'mcp' && <Mcp agent={a} />}
        {tab === 'plugins' && <AgentPlugins agent={a} />}
        {tab === 'memory' && <Memories agent={a} />}
        {tab === 'skills' && <SkillsTab agent={a} />}
        {tab === 'harness' && <HarnessTab agent={a} />}
        {tab === 'schedules' && <Schedules agent={a} />}
        {tab === 'webhooks' && <Webhooks agent={a} />}
        {tab === 'accounts' && <AccountsTab agent={a} />}
        {tab === 'evals' && <EvalsTab agent={a} />}
        {tab === 'vault' && <AgentVault agent={a} />}
      </div>
      {taskOpen && <RunTaskModal agent={a} onClose={() => setTaskOpen(false)} />}
    </Page>
  )
}

function RunTaskModal({ agent, onClose }: { agent: Agent; onClose: () => void }) {
  const nav = useNavigate()
  const [prompt, setPrompt] = useState('')
  const run = useMutation({
    mutationFn: () => post<{ session_id: string }>(`/api/agents/${agent.id}/tasks`, { prompt }),
    onSuccess: (r) => nav(`/chat/${r.session_id}`),
  })
  return (
    <Modal
      title={t('agent.runTaskTitle', { name: agent.name })}
      subtitle={t('agent.runTaskSub')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!prompt.trim() || run.isPending} onClick={() => run.mutate()}>
            {t('agent.startTask')}
          </Button>
        </>
      }
    >
      <Textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder={t('agent.describeTask')} autoFocus className="min-h-[120px]" />
      <ErrorText error={run.error} />
    </Modal>
  )
}

/** The organization mail server the Email tool sends through. */
function MailServerSelect({ value, onChange, agentName }: { value: string | null; onChange: (id: string | null) => void; agentName: string }) {
  const { org, isAdmin } = useOrg()
  const hosts = useMailHosts()
  const [creating, setCreating] = useState(false)
  const slug = agentName.toLowerCase().replace(/[^a-z0-9._-]+/g, '-').replace(/^[-.]+|[-.]+$/g, '')
  const servers = useQuery({ queryKey: ['mail-servers', org.id], queryFn: () => api<MailServer[]>(`/api/orgs/${org.id}/mail-servers`) })
  const picked = servers.data?.find((m) => m.id === value)
  const hint = !servers.data
    ? undefined
    : servers.data.length === 0
      ? t('agent.mailNone')
      : !picked
        ? t('agent.mailPick')
        : picked.allowed_recipients.length
          ? t('agent.mailOnly', { list: picked.allowed_recipients.join(', ') })
          : t('agent.mailAny')
  return (
    <div className="grid grid-cols-2 gap-4">
      <Field label={t('agent.mailServer')} hint={hint}>
        <Select value={value ?? ''} onChange={(e) => onChange(e.target.value || null)}>
          <option value="">{t('common.none')}</option>
          {servers.data?.map((m) => (
            <option key={m.id} value={m.id}>
              {m.name} · {m.from_name ? `${m.from_name} <${m.from_address}>` : m.from_address}
            </option>
          ))}
        </Select>
      </Field>
      {isAdmin && !!hosts.data?.length && (
        <div className="flex items-end pb-[1px]">
          <Button icon={<Plus size={14} />} onClick={() => setCreating(true)}>
            {t('mailhost.newMailboxFor')}
          </Button>
        </div>
      )}
      {creating && <NewMailboxModal initial={{ local: slug, display: agentName, name: agentName }} onClose={() => setCreating(false)} onCreated={(id) => onChange(id)} />}
    </div>
  )
}

function Settings({ agent, onSaved }: { agent: Agent; onSaved: () => void }) {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const providers = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`), select: chatProviders })
  const [f, setF] = useState(() => ({ ...agent }))
  useEffect(() => setF({ ...agent }), [agent])
  const ro = !agent.can_manage
  const provider = providers.data?.find((p) => p.id === f.credential_id)

  const save = useMutation({
    mutationFn: () =>
      patch(`/api/agents/${agent.id}`, {
        name: f.name,
        description: f.description,
        team_id: f.team_id,
        credential_id: f.credential_id,
        model: f.model,
        effort: f.effort,
        system_prompt: f.system_prompt,
        tools: f.tools,
        permissions: f.permissions,
        mail_server_id: f.mail_server_id,
        character: f.character,
        character_color: f.character_color,
      }),
    onSuccess: () => {
      onSaved()
      qc.invalidateQueries({ queryKey: ['agents'] })
    },
  })
  const remove = useMutation({
    mutationFn: () => del(`/api/agents/${agent.id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['agents'] })
      nav('/agents')
    },
  })
  const setPerm = (k: keyof Perms, v: boolean) => setF({ ...f, permissions: { ...f.permissions, [k]: v } })
  const toggleTool = (t: string, on: boolean) => setF({ ...f, tools: on ? [...f.tools, t] : f.tools.filter((x) => x !== t) })

  return (
    <div className="grid grid-cols-[1fr_380px] gap-6">
      <form
        id="agent-settings"
        className="flex flex-col gap-5"
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
      >
        <fieldset disabled={ro} className="contents">
          <div className="flex flex-col gap-2">
            <span className="text-[13px] text-fg-2">{t('agent.character')}</span>
            <CharacterPicker value={f.character} color={f.character_color} onChange={(character) => setF({ ...f, character })} disabled={ro} />
            <ColorPicker character={f.character} value={f.character_color} onChange={(character_color) => setF({ ...f, character_color })} disabled={ro} />
          </div>
          <div className="grid grid-cols-2 gap-4">
            <Field label={t('common.name')}>
              <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} />
            </Field>
            <Field label={t('common.team')}>
              <TeamSelect value={f.team_id ?? ''} onChange={(id) => setF({ ...f, team_id: id || null })} allowNone={isAdmin} />
            </Field>
            <Field label={t('common.provider')}>
              <Select value={f.credential_id ?? ''} onChange={(e) => setF({ ...f, credential_id: e.target.value })}>
                {providers.data?.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label={t('common.model')}>
              <ModelSelect provider={provider} value={f.model} onChange={(m) => setF({ ...f, model: m })} />
            </Field>
          </div>
          <Field label={t('agent.description')}>
            <Input value={f.description} onChange={(e) => setF({ ...f, description: e.target.value })} placeholder={t('agent.descriptionPh')} />
          </Field>
          {provider?.kind !== 'echo' && (
            <Field label={t('agent.effort')} hint={provider ? kindInfo(provider.kind)?.effortHint : undefined}>
              <Segmented
                className="self-start"
                value={f.effort ?? 'default'}
                onChange={(v) => setF({ ...f, effort: v === 'default' ? null : v })}
                options={[{ id: 'default', label: t('effort.default') }, ...EFFORTS.map((e) => ({ id: e, label: e }))]}
              />
            </Field>
          )}
          <Field label={t('agent.systemPrompt')}>
            <Textarea value={f.system_prompt} onChange={(e) => setF({ ...f, system_prompt: e.target.value })} className="min-h-[120px]" placeholder={t('agent.systemPromptPh')} />
          </Field>
          <div className="flex flex-col gap-2">
            <span className="text-[13px] text-fg-2">{t('agent.tools')}</span>
            <div className="grid grid-cols-3 gap-3">
              {Object.entries(TOOL_META).map(([k, m]) => (
                <div key={k} className={cx('flex min-h-[96px] flex-col rounded-ui border p-3', f.tools.includes(k) ? 'border-line-strong' : 'border-line opacity-60')}>
                  <div className="flex items-start justify-between text-fg-2">
                    {m.icon}
                    <Checkbox checked={f.tools.includes(k)} onChange={(v) => !ro && toggleTool(k, v)} />
                  </div>
                  <span className="mt-2 text-[14px]">{m.label}</span>
                  <span className="mt-1 font-mono text-[11px] leading-tight text-fg-3">{k === 'email' && agent.mail_server ? `send_email · ${agent.mail_server.name}` : m.sub}</span>
                </div>
              ))}
            </div>
          </div>
          {f.tools.includes('email') && <MailServerSelect value={f.mail_server_id} onChange={(id) => setF({ ...f, mail_server_id: id })} agentName={f.name} />}
        </fieldset>
        <ErrorText error={save.error} />
        {save.isSuccess && !save.isPending && <p className="text-[13px] text-ok">{t('agent.saved')}</p>}
        {agent.can_manage && (
          <div className="mt-6 flex items-center justify-between rounded-ui border border-err/30 px-4 py-3">
            <div>
              <p className="text-[14px]">{t('agent.delete')}</p>
              <p className="text-[12.5px] text-fg-3">{t('agent.deleteBody')}</p>
            </div>
            <Button type="button" variant="danger" onClick={() => confirm(t('agent.deleteConfirm', { name: agent.name })) && remove.mutate()}>
              {t('common.delete')}
            </Button>
          </div>
        )}
      </form>
      <div className="flex flex-col gap-6">
        <AgentVms agent={agent} />
        <AgentBuckets agent={agent} />
        <Panel title={t('agent.perms')}>
          {(
            [
              ['vm_create', t('perm.vm_create'), t('perm.vm_create.sub')],
              ['vm_destroy', t('perm.vm_destroy'), t('perm.vm_destroy.sub')],
              ['mcp_add', t('perm.mcp_add'), t('perm.mcp_add.sub')],
              ['schedules', t('perm.schedules'), t('perm.schedules.sub')],
              ['vault_save', t('perm.vault_save'), t('perm.vault_save.sub')],
            ] as const
          ).map(([k, title, s]) => (
            <div key={k} className="flex items-center justify-between gap-4 border-b border-line px-4 py-3 last:border-b-0">
              <div>
                <p className="text-[14px]">{title}</p>
                <p className="text-[12.5px] text-fg-3">{s}</p>
              </div>
              <Toggle checked={!!f.permissions[k]} onChange={(v) => setPerm(k, v)} disabled={ro} />
            </div>
          ))}
        </Panel>
        {!ro && JSON.stringify(f.permissions) !== JSON.stringify(agent.permissions) && <p className="-mt-3 text-[12.5px] text-warn">{t('agent.permsAfterSave')}</p>}
      </div>
    </div>
  )
}

function AgentVms({ agent }: { agent: Agent }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const [menu, setMenu] = useState<string | null>(null)
  const [attach, setAttach] = useState(false)
  const [newVm, setNewVm] = useState(false)
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => api<Vm[]>(`/api/orgs/${org.id}/vms`) })
  const full = (id: string) => vms.data?.find((v) => v.id === id)
  const def = agent.vms.find((v) => v.is_default)?.id
  const setVms = useMutation({
    mutationFn: (b: { vm_ids: string[]; default?: string }) => put(`/api/agents/${agent.id}/vms`, b),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['agent', agent.id] })
      qc.invalidateQueries({ queryKey: ['vms'] })
      setMenu(null)
      setAttach(false)
    },
  })
  const ids = agent.vms.map((v) => v.id)
  const candidates = (vms.data ?? []).filter((v) => !ids.includes(v.id) && (!v.team_id || v.team_id === agent.team_id))

  return (
    <Panel title={t('agent.execVms')}>
      {agent.vms.length === 0 && <p className="px-4 py-3 text-[13px] text-warn">{t('agent.noVmAttached')}</p>}
      {agent.vms.map((v) => {
        const fv = full(v.id)
        return (
          <div key={v.id} className="relative flex items-center gap-3 border-b border-line px-4 py-3">
            <Dot status={v.status} />
            <button className="min-w-0 flex-1 cursor-pointer text-left" onClick={() => nav(`/computers/${v.id}`)}>
              <span className="flex items-center gap-2 font-mono text-[13.5px]">
                {v.name} {v.is_default && <Tag>{t('agent.default')}</Tag>}
              </span>
              <span className="block truncate text-[12px] text-fg-3">
                {fv?.created_by_agent === agent.id ? t('agent.createdByAgent') : ''}
                {v.node ?? t('agent.unplaced')}
                {fv ? ` · ${fv.cpus} vCPU · ${mem(fv.memory_mb)}` : ''}
              </span>
            </button>
            {agent.can_manage && (
              <button className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => setMenu(menu === v.id ? null : v.id)}>
                <MoreHorizontal size={16} />
              </button>
            )}
            {menu === v.id && (
              <div className="absolute top-10 right-4 z-10 w-[170px] rounded-ui border border-line-strong bg-surface p-1 shadow-xl">
                <button disabled={v.is_default} className="w-full cursor-pointer rounded-[4px] px-3 py-2 text-left text-[13px] hover:bg-raised disabled:opacity-40" onClick={() => setVms.mutate({ vm_ids: ids, default: v.id })}>
                  {t('agent.makeDefault')}
                </button>
                <button
                  disabled={ids.length <= 1}
                  title={ids.length <= 1 ? t('agent.needOneVm') : undefined}
                  className="w-full cursor-pointer rounded-[4px] px-3 py-2 text-left text-[13px] text-err hover:bg-raised disabled:opacity-40"
                  onClick={() => setVms.mutate({ vm_ids: ids.filter((x) => x !== v.id), default: def === v.id ? undefined : def })}
                >
                  {t('agent.detach')}
                </button>
              </div>
            )}
          </div>
        )
      })}
      {agent.can_manage && (
        <div className="flex items-center justify-between px-4 py-3">
          <div className="flex gap-1">
            <Button size="sm" variant="ghost" icon={<Plus size={14} />} onClick={() => setAttach(!attach)}>
              {t('agent.attachVm')}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setNewVm(true)}>
              {t('common.newVm')}
            </Button>
          </div>
          <span className="font-mono text-[11.5px] text-fg-3">{t('agent.minMax')}</span>
        </div>
      )}
      {attach && (
        <div className="border-t border-line">
          {candidates.length === 0 && <p className="px-4 py-3 text-[13px] text-fg-3">{t('agent.noCandidates')}</p>}
          {candidates.map((v) => (
            <button key={v.id} onClick={() => setVms.mutate({ vm_ids: [...ids, v.id], default: def })} className="flex w-full cursor-pointer items-center gap-3 px-4 py-2 text-left hover:bg-raised">
              <Dot status={v.status} />
              <span className="font-mono text-[13px]">{v.name}</span>
              <span className="ml-auto font-mono text-[11.5px] text-fg-3">{v.node_name}</span>
            </button>
          ))}
        </div>
      )}
      <div className="px-4">
        <ErrorText error={setVms.error} />
      </div>
      {newVm && <NewVmModal attachTo={agent.id} onClose={() => setNewVm(false)} />}
    </Panel>
  )
}

function Runs({ agentId, agentName, canExport }: { agentId: string; agentName: string; canExport?: boolean }) {
  const nav = useNavigate()
  const [exporting, setExporting] = useState(false)
  const [q, setQ] = useState('')
  const [query, setQuery] = useState('')
  useEffect(() => {
    const h = setTimeout(() => setQuery(q.trim()), 300)
    return () => clearTimeout(h)
  }, [q])
  const s = useQuery({
    queryKey: ['sessions', agentId, query],
    queryFn: () => api<SessionSummary[]>(`/api/agents/${agentId}/sessions?` + new URLSearchParams(query ? { q: query, limit: '50' } : { limit: '100' })),
    refetchInterval: query ? false : 5000,
    placeholderData: keepPreviousData,
  })
  const searching = !!query
  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-4">
        <div className="flex items-center gap-4">
          <div className="relative w-[360px]">
            <Search size={14} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-fg-3" />
            <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t('runs.search')} className="pl-9" />
          </div>
          {searching && s.data && <span className="font-mono text-[11.5px] text-fg-3">{t('runs.keyword', { n: s.data.length })}</span>}
        </div>
        <div className="flex items-center gap-4">
          {q && (
            <button className="cursor-pointer font-mono text-[12px] text-fg-3 hover:text-fg-2" onClick={() => setQ('')}>
              {t('runs.clear')}
            </button>
          )}
          {canExport && (
            <Button icon={<Download size={14} />} onClick={() => setExporting(true)}>
              {t('export.button')}
            </Button>
          )}
        </div>
      </div>
      {exporting && <ExportModal agentId={agentId} agentName={agentName} onClose={() => setExporting(false)} />}
      <ErrorText error={s.error} />
      <Panel>
        {s.data?.length === 0 ? (
          searching ? <Empty title={t('runs.noMatch')} /> : <Empty title={t('overview.noRuns')}>{t('agent.noRunsBody')}</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>{t('col.title')}</Th>
                <Th className="w-[100px]">{t('col.trigger')}</Th>
                {searching ? <Th className="w-[90px]">{t('col.matches')}</Th> : <Th className="w-[110px]">{t('col.status')}</Th>}
                {!searching && <Th className="w-[130px]">{t('col.tokens')}</Th>}
                {!searching && <Th className="w-[120px]">{t('col.by')}</Th>}
                <Th className="w-[120px]">{t('col.updated')}</Th>
              </tr>
            </thead>
            <tbody>
              {s.data?.map((r) => (
                <tr key={r.id} className="cursor-pointer align-top hover:bg-surface/50" onClick={() => nav(`/chat/${r.id}`)}>
                  <Td className={searching ? 'py-3' : undefined}>
                    <div className="truncate">{r.title || t('common.untitled')}</div>
                    {r.snippets?.map((x) => (
                      <div key={x.message_id} className="mt-1 flex gap-2 text-[12px]">
                        <span className="w-[64px] shrink-0 font-mono text-[11px] text-fg-3">{x.role}</span>
                        <span className="truncate text-fg-3">{x.text}</span>
                      </div>
                    ))}
                  </Td>
                  <Td className={searching ? 'py-3' : undefined}>
                    <Tag>{tr('trigger', r.kind)}</Tag>
                  </Td>
                  {searching ? (
                    <Td className="py-3 font-mono text-[12.5px] text-fg-2">{r.matches ?? 0}</Td>
                  ) : (
                    <Td>
                      <Status status={r.status === 'running' || r.status === 'queued' ? 'active' : r.status} label={tr('status', r.status)} />
                    </Td>
                  )}
                  {!searching && (
                    <Td className="font-mono text-[12px] text-fg-2">
                      {t('chat.tokensInOut', { in: compact(r.input_tokens), out: compact(r.output_tokens) })}
                      {!!r.cache_read_tokens && r.input_tokens > 0 && <span className="block text-fg-3">{t('runs.cached', { pct: Math.round((r.cache_read_tokens / r.input_tokens) * 100) })}</span>}
                    </Td>
                  )}
                  {!searching && <Td className="truncate text-fg-2">{r.created_by ?? tr('trigger', r.kind)}</Td>}
                  <Td className={cx('font-mono text-[12px] text-fg-3', searching && 'py-3')}>{clock(r.updated_at)}</Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  )
}

function LongTermMemoryPanel({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const doc = useQuery({ queryKey: ['long-term-memory', agent.id], queryFn: () => api<LongTermMemory>(`/api/agents/${agent.id}/long-term-memory`) })
  const [text, setText] = useState<string | null>(null)
  const save = useMutation({
    mutationFn: () => put<LongTermMemory>(`/api/agents/${agent.id}/long-term-memory`, { content: text ?? '' }),
    onSuccess: (d) => {
      qc.setQueryData(['long-term-memory', agent.id], d)
      setText(null)
    },
  })
  const d = doc.data
  if (!d) return <ErrorText error={doc.error} />
  const value = text ?? d.content
  const n = [...value].length
  const dirty = text !== null && text !== d.content

  return (
    <Panel title={t('ltm.title')} action={<span className="font-mono text-[11px] text-fg-3">{t('ltm.meta')}</span>} bodyClass="flex flex-col gap-3 p-4">
      <Textarea
        value={value}
        readOnly={!agent.can_manage}
        onChange={(e) => setText(e.target.value)}
        placeholder={t('ltm.placeholder')}
        className="min-h-[132px] font-mono text-[12.5px]"
      />
      <ErrorText error={save.error} />
      <div className="flex items-center justify-between gap-4">
        <span className={cx('font-mono text-[11.5px]', n > d.max ? 'text-err' : 'text-fg-3')}>
          {n > d.max ? t('ltm.over', { n: n - d.max }) : t('ltm.count', { n: n.toLocaleString(), max: d.max.toLocaleString() })}
          {' · '}
          {save.isSuccess && !dirty ? t('ltm.saved') : t('ltm.applies')}
          {d.updated_at && ` · ${t('ltm.updated', { ago: ago(d.updated_at) })}`}
        </span>
        {agent.can_manage && (
          <Button variant="primary" disabled={!dirty || n > d.max || save.isPending} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        )}
      </div>
    </Panel>
  )
}

function Memories({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const nav = useNavigate()
  const [q, setQ] = useState('')
  const [query, setQuery] = useState('')
  const [limit, setLimit] = useState(100)
  const [open, setOpen] = useState<string | null>(null)
  useEffect(() => {
    const h = setTimeout(() => setQuery(q.trim()), 300)
    return () => clearTimeout(h)
  }, [q])
  const list = useQuery({
    queryKey: ['memories', agent.id, query, limit],
    queryFn: () => api<MemoryList>(`/api/agents/${agent.id}/memories?` + new URLSearchParams(query ? { q: query } : { limit: String(limit) })),
    placeholderData: keepPreviousData,
  })
  const remove = useMutation({
    mutationFn: (name: string) => del(`/api/agents/${agent.id}/memories/${encodeURIComponent(name)}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['memories', agent.id] }),
  })
  const d = list.data
  const model = d?.embedding?.slice(d.embedding.indexOf(':') + 1)
  const searching = !!query

  return (
    <div className="flex flex-col gap-4">
      <LongTermMemoryPanel agent={agent} />
      <MemoryReviewPanels agent={agent} />
      <div className="flex items-center justify-between gap-4">
        <div className="flex items-center gap-4">
          <div className="relative w-[360px]">
            <Search size={14} className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-fg-3" />
            <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder={d?.embedding ? t('memory.search') : t('memory.searchKeywords')} className="pl-9" />
          </div>
          {d && (
            <span className="inline-flex items-center gap-2 font-mono text-[11.5px] text-fg-3">
              <Dot status={d.embedding && d.search !== 'keyword' ? 'online' : 'idle'} />
              {!d.embedding ? t('memory.keyword') : searching && d.search === 'keyword' ? t('memory.keywordFallback') : t('memory.semantic', { model: model ?? '' })}
            </span>
          )}
        </div>
        {d && <span className="font-mono text-[12px] text-fg-3">{t('memory.count', { n: d.total })}</span>}
      </div>
      {d?.note && <p className="font-mono text-[12px] text-warn">{d.note}</p>}
      <ErrorText error={list.error ?? remove.error} />
      <Panel title={t('memory.title')} action={<span className="label-caps">{searching ? t('memory.score') : t('memory.updated')}</span>}>
        {d && d.total === 0 ? (
          <Empty icon={<Brain size={26} />} title={t('memory.none')}>
            {agent.tools.includes('memory') ? t('memory.noneBody') : t('memory.toolOff')}
          </Empty>
        ) : d && d.items.length === 0 ? (
          <Empty title={t('memory.noMatch')} />
        ) : (
          d?.items.map((m) => {
            const isOpen = open === m.name
            return (
              <div key={m.name} className="border-b border-line px-4 py-3 last:border-b-0">
                <div className="flex cursor-pointer items-center gap-3" onClick={() => setOpen(isOpen ? null : m.name)}>
                  <span className="text-fg-3">{isOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}</span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate font-mono text-[13px]">{m.name}</span>
                      {d.embedding && !searching && !m.indexed && <Tag>{t('memory.notIndexed')}</Tag>}
                    </div>
                    <div className="truncate text-[12px] text-fg-3">{m.description}</div>
                  </div>
                  <span className="shrink-0 font-mono text-[12px] text-fg-3">{searching ? (m.score ?? 0).toFixed(2) : ago(m.updated_at)}</span>
                  {agent.can_manage && (
                    <button
                      className="cursor-pointer text-fg-3 hover:text-err"
                      onClick={(e) => {
                        e.stopPropagation()
                        if (confirm(t('memory.deleteConfirm', { name: m.name }))) remove.mutate(m.name)
                      }}
                    >
                      <Trash2 size={14} />
                    </button>
                  )}
                </div>
                {isOpen && (
                  <div className="mt-3 flex flex-col gap-2 rounded-ui bg-surface p-3">
                    <p className="text-[12.5px] leading-relaxed whitespace-pre-wrap text-fg-2">{m.content}</p>
                    <p className="font-mono text-[11px] text-fg-3">
                      {m.session_id && (
                        <>
                          <button className="cursor-pointer hover:text-fg-2" onClick={() => nav(`/chat/${m.session_id}`)}>
                            {t('memory.fromSession', { id: m.session_id.slice(0, 8) })}
                          </button>
                          {' · '}
                        </>
                      )}
                      {t('memory.updatedAt', { at: dateTime(m.updated_at) })}
                    </p>
                  </div>
                )}
              </div>
            )
          })
        )}
      </Panel>
      {d && !searching && d.items.length < d.total && (
        <div className="flex items-center justify-between">
          <span className="text-[12.5px] text-fg-3">{t('memory.showing', { n: d.items.length, total: d.total })}</span>
          {limit < 500 && (
            <Button size="sm" onClick={() => setLimit(Math.min(500, limit + 100))}>
              {t('memory.showMore')}
            </Button>
          )}
        </div>
      )}
    </div>
  )
}

function Mcp({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const list = useQuery({ queryKey: ['mcp', agent.id], queryFn: () => api<McpServer[]>(`/api/agents/${agent.id}/mcp`) })
  const [f, setF] = useState({ name: '', transport: 'stdio' as 'stdio' | 'http', command: '', args: '', url: '', env: '' })
  const add = useMutation({
    mutationFn: () => {
      const env = Object.fromEntries(
        f.env
          .split('\n')
          .map((l) => l.trim())
          .filter(Boolean)
          .map((l) => {
            const i = l.indexOf(f.transport === 'http' ? ':' : '=')
            return [l.slice(0, i).trim(), l.slice(i + 1).trim()]
          }),
      )
      return post(`/api/agents/${agent.id}/mcp`, {
        name: f.name,
        transport: f.transport,
        command: f.command || null,
        args: f.args.trim() ? f.args.trim().split(/\s+/) : [],
        url: f.url || null,
        env,
      })
    },
    onSuccess: () => {
      setF({ name: '', transport: 'stdio', command: '', args: '', url: '', env: '' })
      qc.invalidateQueries({ queryKey: ['mcp', agent.id] })
      qc.invalidateQueries({ queryKey: ['agent', agent.id] })
    },
  })
  const remove = useMutation({ mutationFn: (mid: string) => del(`/api/agents/${agent.id}/mcp/${mid}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['mcp', agent.id] }) })

  return (
    <div className="grid grid-cols-[1fr_380px] gap-6">
      <Panel>
        {list.data?.length === 0 ? (
          <Empty title={t('mcp.none')}>{t('mcp.noneBody')}</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[160px]">{t('col.name')}</Th>
                <Th className="w-[90px]">{t('col.transport')}</Th>
                <Th>{t('col.commandUrl')}</Th>
                <Th className="w-[60px]" />
              </tr>
            </thead>
            <tbody>
              {list.data?.map((m) => (
                <tr key={m.id}>
                  <Td className="font-mono text-[13px]">
                    {m.name}
                    {m.added_by_agent && <span className="ml-2 font-sans text-[11.5px] text-fg-3">{t('mcp.byAgent')}</span>}
                  </Td>
                  <Td>
                    <Tag>{m.transport}</Tag>
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">
                    {m.transport === 'stdio' ? [m.command, ...m.args].join(' ') : m.url}
                    {m.has_env && <span className="ml-2 text-fg-3">{t('mcp.secrets')}</span>}
                  </Td>
                  <Td>
                    {agent.can_manage && (
                      <button className="cursor-pointer text-fg-3 hover:text-err" onClick={() => remove.mutate(m.id)}>
                        <Trash2 size={15} />
                      </button>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {agent.can_manage && (
        <Panel title={t('mcp.add')} bodyClass="flex flex-col gap-4 p-4">
          <Field label={t('common.name')}>
            <Input mono value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="github" />
          </Field>
          <Segmented value={f.transport} onChange={(tp) => setF({ ...f, transport: tp })} options={[{ id: 'stdio', label: t('mcp.stdio') }, { id: 'http', label: 'HTTP' }]} className="self-start" />
          {f.transport === 'stdio' ? (
            <>
              <Field label={t('mcp.command')}>
                <Input mono value={f.command} onChange={(e) => setF({ ...f, command: e.target.value })} placeholder="npx" />
              </Field>
              <Field label={t('mcp.args')}>
                <Input mono value={f.args} onChange={(e) => setF({ ...f, args: e.target.value })} placeholder="-y @modelcontextprotocol/server-github" />
              </Field>
            </>
          ) : (
            <Field label={t('col.url')}>
              <Input mono value={f.url} onChange={(e) => setF({ ...f, url: e.target.value })} placeholder="https://mcp.example.com/mcp" />
            </Field>
          )}
          <Field label={f.transport === 'stdio' ? t('mcp.env') : t('mcp.headers')} hint={t('mcp.encrypted')}>
            <Textarea value={f.env} onChange={(e) => setF({ ...f, env: e.target.value })} className="min-h-[64px] font-mono text-[12.5px]" />
          </Field>
          <ErrorText error={add.error} />
          <Button variant="primary" disabled={!f.name || add.isPending} onClick={() => add.mutate()}>
            {t('mcp.addServer')}
          </Button>
        </Panel>
      )}
    </div>
  )
}

function useAutomation() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['automation', org.id], queryFn: () => api<Automation>(`/api/orgs/${org.id}/automation`) })
}

function Schedules({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const nav = useNavigate()
  const auto = useAutomation()
  const [f, setF] = useState({ name: '', cron: '0 9 * * 1-5', prompt: '' })
  const mine = auto.data?.schedules.filter((s) => s.agent_id === agent.id) ?? []
  const add = useMutation({
    mutationFn: () => post(`/api/agents/${agent.id}/schedules`, f),
    onSuccess: () => {
      setF({ name: '', cron: '0 9 * * 1-5', prompt: '' })
      qc.invalidateQueries({ queryKey: ['automation'] })
    },
  })
  const toggle = useMutation({ mutationFn: ({ id, enabled }: { id: string; enabled: boolean }) => patch(`/api/schedules/${id}`, { enabled }), onSuccess: () => qc.invalidateQueries({ queryKey: ['automation'] }) })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/schedules/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['automation'] }) })
  const runNow = useMutation({ mutationFn: (id: string) => post<{ session_id: string }>(`/api/schedules/${id}/run`), onSuccess: (r) => nav(`/chat/${r.session_id}`) })

  return (
    <div className="grid grid-cols-[1fr_380px] gap-6">
      <Panel>
        {mine.length === 0 ? (
          <Empty title={t('automation.noSchedules')}>{t('sched.noneBody')}</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>{t('col.name')}</Th>
                <Th className="w-[130px]">{t('col.cronUtc')}</Th>
                <Th className="w-[110px]">{t('col.nextRun')}</Th>
                <Th className="w-[110px]">{t('col.last')}</Th>
                <Th className="w-[60px]">{t('col.on')}</Th>
                <Th className="w-[120px]" />
              </tr>
            </thead>
            <tbody>
              {mine.map((s) => (
                <tr key={s.id}>
                  <Td>
                    <div className="truncate">
                      {s.name}
                      {s.made_by_agent && <span className="ml-2 text-[11.5px] text-fg-3">{t('automation.byAgent')}</span>}
                    </div>
                    <div className="truncate text-[12px] text-fg-3">{s.prompt}</div>
                  </Td>
                  <Td className="font-mono text-[12.5px]">{s.cron}</Td>
                  <Td className="font-mono text-[12px] text-fg-2">{s.enabled ? until(s.next_run_at) : t('automation.paused')}</Td>
                  <Td>{s.last_status ? <Status status={s.last_status} /> : <span className="text-fg-3">—</span>}</Td>
                  <Td>
                    <Toggle checked={s.enabled} onChange={(enabled) => toggle.mutate({ id: s.id, enabled })} disabled={!agent.can_manage} />
                  </Td>
                  <Td className="text-right">
                    {agent.can_manage && (
                      <span className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" onClick={() => runNow.mutate(s.id)}>
                          {t('sched.runNow')}
                        </Button>
                        <button className="cursor-pointer px-1 text-fg-3 hover:text-err" onClick={() => remove.mutate(s.id)}>
                          <Trash2 size={15} />
                        </button>
                      </span>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {agent.can_manage && (
        <Panel title={t('sched.new')} bodyClass="flex flex-col gap-4 p-4">
          <Field label={t('common.name')}>
            <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder={t('sched.namePh')} />
          </Field>
          <Field label={t('col.cron')} hint={t('sched.cronHint')}>
            <Input mono value={f.cron} onChange={(e) => setF({ ...f, cron: e.target.value })} />
          </Field>
          <Field label={t('sched.prompt')}>
            <Textarea value={f.prompt} onChange={(e) => setF({ ...f, prompt: e.target.value })} />
          </Field>
          <ErrorText error={add.error} />
          <Button variant="primary" disabled={!f.prompt.trim() || add.isPending} onClick={() => add.mutate()}>
            {t('sched.add')}
          </Button>
        </Panel>
      )}
    </div>
  )
}

function Webhooks({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const auto = useAutomation()
  const [f, setF] = useState({ name: '', prompt_template: t('hook.defaultTemplate') })
  const [created, setCreated] = useState<{ url: string; secret: string } | null>(null)
  const mine = auto.data?.webhooks.filter((w) => w.agent_id === agent.id) ?? []
  const add = useMutation({
    mutationFn: () => post<{ url: string; secret: string }>(`/api/agents/${agent.id}/webhooks`, f),
    onSuccess: (r) => {
      setCreated(r)
      qc.invalidateQueries({ queryKey: ['automation'] })
    },
  })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/webhooks/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['automation'] }) })

  return (
    <div className="grid grid-cols-[1fr_380px] gap-6">
      <Panel>
        {mine.length === 0 ? (
          <Empty title={t('automation.noWebhooks')}>{t('hook.noneBody')}</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[150px]">{t('col.name')}</Th>
                <Th>{t('col.url')}</Th>
                <Th className="w-[100px]">{t('col.created')}</Th>
                <Th className="w-[50px]" />
              </tr>
            </thead>
            <tbody>
              {mine.map((w) => (
                <tr key={w.id}>
                  <Td className="truncate">{w.name}</Td>
                  <Td className="truncate font-mono text-[12px] text-fg-2">{w.url}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{t('time.ago', { t: ago(w.created_at) })}</Td>
                  <Td>
                    {agent.can_manage && (
                      <button className="cursor-pointer text-fg-3 hover:text-err" onClick={() => remove.mutate(w.id)}>
                        <Trash2 size={15} />
                      </button>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {agent.can_manage && (
        <Panel title={t('hook.new')} bodyClass="flex flex-col gap-4 p-4">
          <Field label={t('common.name')}>
            <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder="github-issues" />
          </Field>
          <Field label={t('hook.template')} hint={t('hook.templateHint')}>
            <Textarea value={f.prompt_template} onChange={(e) => setF({ ...f, prompt_template: e.target.value })} className="font-mono text-[12.5px]" />
          </Field>
          <ErrorText error={add.error} />
          <Button variant="primary" disabled={add.isPending} onClick={() => add.mutate()}>
            {t('hook.create')}
          </Button>
        </Panel>
      )}
      {created && (
        <Modal title={t('hook.created')} subtitle={t('hook.copySecret')} onClose={() => setCreated(null)} footer={<Button variant="primary" onClick={() => setCreated(null)}>{t('common.done')}</Button>}>
          <Field label={t('col.url')}>
            <Copyable value={created.url} />
          </Field>
          <Field label={t('hook.secret')}>
            <Copyable value={created.secret} />
          </Field>
          <Field label={t('hook.example')}>
            <Copyable value={`curl -X POST ${created.url} -H 'X-GX-Secret: ${created.secret}' -H 'content-type: application/json' -d '{"hello":"world"}'`} />
          </Field>
        </Modal>
      )}
    </div>
  )
}

