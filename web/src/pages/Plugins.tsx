import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CircleArrowUp, ExternalLink, Lock, Package, Plus, Puzzle, RefreshCw, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { api, del, patch, post, type CatalogPlugin, type InstalledPlugin, type PluginHook, type PluginPanel, type PluginRepo } from '../api'
import { VarRow } from '../components/AgentPlugins'
import { InstallPluginModal } from '../components/InstallPlugin'
import { PluginApiModal, apiNeedsSetup } from '../components/PluginApi'
import { PluginSettingsModal } from '../components/PluginSettings'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Button, Dot, Empty, ErrorText, Input, PageHeader, Panel, SearchBox, Tag, Toggle, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t, tr } from '../i18n'

/** Plugins shown per repository before "Show all". */
const FOLD = 8

export function usePluginRepos() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['plugin-repos', org.id], queryFn: () => api<PluginRepo[]>(`/api/orgs/${org.id}/plugin-repos`) })
}

function matches(p: CatalogPlugin, q: string) {
  if (!q) return true
  const hay = [p.name, p.description, p.category ?? '', p.author ?? '', ...p.skills.map((s) => s.name), ...p.mcp.map((m) => m.name), ...(p.channels ?? []).map((c) => c.title), ...(p.providers ?? []).map((m) => m.title)].join(' ').toLowerCase()
  return q
    .toLowerCase()
    .split(/\s+/)
    .every((w) => hay.includes(w))
}

export default function Plugins() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [params, setParams] = useSearchParams()
  const forAgent = params.get('agent') ?? undefined
  const repos = usePluginRepos()
  const [q, setQ] = useState('')
  const [installing, setInstalling] = useState<{ repo: PluginRepo; plugin: CatalogPlugin } | null>(null)
  const [settings, setSettings] = useState<{ repo: string; plugin: string } | null>(null)
  // Read from the list, so the window follows changes and closes with the last copy.
  const setRepo = repos.data?.find((r) => r.id === settings?.repo)
  const setPlugin = setRepo?.plugins.find((p) => p.name === settings?.plugin && isInstalled(p))
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['plugin-repos', org.id] })
    qc.invalidateQueries({ queryKey: ['org-plugins', org.id] })
    qc.invalidateQueries({ queryKey: ['plugin-providers', org.id] })
    qc.invalidateQueries({ queryKey: ['providers', org.id] })
    qc.invalidateQueries({ queryKey: ['plugins'] })
    // Its themes, pages and changes of pages.
    qc.invalidateQueries({ queryKey: ['look', org.id] })
    qc.invalidateQueries({ queryKey: ['themes', org.id] })
  }

  return (
    <Page>
      <PageHeader title={t('nav.plugins')} subtitle={t('plugins.subtitle', { org: org.name })} actions={<SearchBox value={q} onChange={setQ} placeholder={t('plugins.search')} className="w-[280px]" />} />
      <div className="mt-6 grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_320px] items-start gap-6">
        <div className="flex min-w-0 flex-col gap-8">
          {repos.isLoading && <p className="text-[13px] text-fg-3">{t('plugins.loading')}</p>}
          <ErrorText error={repos.error} />
          {repos.data?.length === 0 && (
            <Panel>
              <Empty icon={<Puzzle size={26} />} title={t('plugins.noRepos')}>
                {t('plugins.noReposBody')}
              </Empty>
            </Panel>
          )}
          {repos.data?.map((r) => <RepoSection key={r.id} repo={r} q={q} forAgent={forAgent} onInstall={(plugin) => setInstalling({ repo: r, plugin })} onSettings={(plugin) => setSettings({ repo: r.id, plugin: plugin.name })} />)}
        </div>
        <div className="sticky top-0 flex flex-col gap-4">
          <OrgPlugins isAdmin={isAdmin} onChange={refresh} />
          <Repositories repos={repos.data ?? []} isAdmin={isAdmin} onChange={refresh} />
        </div>
      </div>
      {setRepo && setPlugin && !installing && (
        <PluginSettingsModal
          repo={setRepo}
          plugin={setPlugin}
          onInstall={() => {
            setSettings(null)
            setInstalling({ repo: setRepo, plugin: setPlugin })
          }}
          onChange={refresh}
          onClose={() => setSettings(null)}
        />
      )}
      {installing && (
        <InstallPluginModal
          repo={installing.repo}
          plugin={installing.plugin}
          preselect={forAgent}
          onClose={() => setInstalling(null)}
          onDone={() => {
            setInstalling(null)
            refresh()
            if (forAgent) setParams({})
          }}
        />
      )}
    </Page>
  )
}

const isInstalled = (p: CatalogPlugin) => !!p.installed_for_org || p.installed_on.length > 0

function RepoSection({ repo, q, forAgent, onInstall, onSettings }: { repo: PluginRepo; q: string; forAgent?: string; onInstall: (p: CatalogPlugin) => void; onSettings: (p: CatalogPlugin) => void }) {
  const [all, setAll] = useState(false)
  const found = repo.plugins.filter((p) => matches(p, q))
  if (q && found.length === 0) return null
  const shown = all || q ? found : found.slice(0, FOLD)
  return (
    <section className="flex flex-col gap-3">
      <div className="flex min-w-0 items-center gap-3">
        <Package size={15} className="shrink-0 text-fg-2" />
        <span className="truncate text-[14px] font-semibold">{repo.name || repo.source}</span>
        <Tag>{repo.is_default ? t('plugins.official') : t('plugins.community')}</Tag>
        <a href={repo.url} target="_blank" rel="noreferrer" className="flex min-w-0 items-center gap-1 truncate font-mono text-[12px] text-fg-3 hover:text-fg-2">
          {repo.source} <ExternalLink size={11} className="shrink-0" />
        </a>
        <span className="ml-auto shrink-0 font-mono text-[11.5px] text-fg-3">{t('plugins.count', { n: repo.plugins.length })}</span>
      </div>
      {repo.description && <p className="-mt-1 text-[13px] text-fg-2">{repo.description}</p>}
      {repo.error && <p className="rounded-ui border border-warn/40 bg-warn/10 px-3 py-2 text-[12.5px] text-warn">{t('plugins.syncError', { error: repo.error })}</p>}
      {repo.plugins.length === 0 && !repo.error && <p className="text-[13px] text-fg-3">{t('plugins.emptyRepo')}</p>}
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        {shown.map((p) => (
          // Someone who comes from an agent's page still installs what that agent does not have.
          <PluginCard key={p.name} plugin={p} installed={isInstalled(p) && (!forAgent || !!p.installed_for_org || p.installed_on.some((a) => a.id === forAgent))} onInstall={() => onInstall(p)} onSettings={() => onSettings(p)} />
        ))}
      </div>
      {!q && !all && found.length > FOLD && (
        <button onClick={() => setAll(true)} className="cursor-pointer self-start text-[13px] text-fg-2 hover:text-fg">
          {t('plugins.showAll', { n: found.length })}
        </button>
      )}
    </section>
  )
}

export function offerTags(p: { skills: unknown[]; mcp: unknown[]; vars: unknown[]; channels?: { title: string }[]; providers?: { title: string }[]; api?: unknown; panel?: PluginPanel | null; hooks?: PluginHook[] }) {
  const tags: string[] = []
  const n = (k: string, c: number) => tr(k, c === 1 ? 'one' : 'other', { n: c })
  if (p.skills.length) tags.push(n('plugins.skills', p.skills.length))
  if (p.mcp.length) tags.push(t('plugins.mcp', { n: p.mcp.length }))
  for (const c of p.channels ?? []) tags.push(t('plugins.channelTag', { name: c.title }))
  for (const m of p.providers ?? []) tags.push(t('plugins.providerTag', { name: m.title }))
  if (p.api) tags.push(t('plugins.apiTag'))
  for (const x of p.panel?.themes ?? []) tags.push(t('plugins.themeTag', { name: x.title }))
  for (const x of p.panel?.pages ?? []) tags.push(t('plugins.pageTag', { name: x.title }))
  if (p.panel?.changes.length) tags.push(t('plugins.changesTag'))
  for (const e of new Set((p.hooks ?? []).map((h) => h.event))) tags.push(t('plugins.hookTag', { event: e }))
  if (p.vars.length) tags.push(n('plugins.settings', p.vars.length))
  return tags
}

function PluginCard({ plugin: p, installed, onInstall, onSettings }: { plugin: CatalogPlugin; installed: boolean; onInstall: () => void; onSettings: () => void }) {
  const on = p.installed_on
  return (
    <div className="flex min-w-0 flex-col gap-3 rounded-ui border border-line p-4">
      <div className="flex min-w-0 items-center gap-3">
        <span className="flex size-7 shrink-0 items-center justify-center rounded-ui border border-line bg-surface">
          <Puzzle size={14} />
        </span>
        <span className="truncate font-mono text-[13px] font-medium">{p.name}</span>
        {p.version && <span className="shrink-0 font-mono text-[11px] text-fg-3">v{p.version}</span>}
        {(p.installed_for_org || on.length > 0) && (
          <span className="ml-auto flex min-w-0 items-center gap-1.5 font-mono text-[11px] text-fg-2" title={on.map((a) => a.name).join(', ')}>
            <Dot status="online" />
            <span className="truncate">{p.installed_for_org ? t('plugins.onOrg') : on.length === 1 ? on[0].name : t('plugins.onAgents', { n: on.length })}</span>
          </span>
        )}
      </div>
      <p className={cx('line-clamp-3 text-[12.5px] leading-[1.45] text-fg-2', !p.description && 'text-fg-3')}>{p.description || t('plugins.noDescription')}</p>
      <div className="mt-auto flex items-center gap-2">
        <div className="flex min-w-0 flex-1 flex-wrap gap-1">
          {offerTags(p).map((x) => (
            <Tag key={x}>{x}</Tag>
          ))}
          {p.external && <Tag>{t('plugins.external')}</Tag>}
          {p.error && (
            <span title={p.error}>
              <Tag tone="warn">{t('plugins.unavailable')}</Tag>
            </span>
          )}
        </div>
        {installed ? (
          <Button size="sm" onClick={onSettings}>
            {t('plugins.settingsButton')}
          </Button>
        ) : (
          <Button size="sm" variant="primary" icon={<Plus size={13} />} disabled={!!p.error} onClick={onInstall}>
            {t('plugins.install')}
          </Button>
        )}
      </div>
    </div>
  )
}

function Repositories({ repos, isAdmin, onChange }: { repos: PluginRepo[]; isAdmin: boolean; onChange: () => void }) {
  const { org } = useOrg()
  const [source, setSource] = useState('')
  const add = useMutation({
    mutationFn: () => post(`/api/orgs/${org.id}/plugin-repos`, { source }),
    onSuccess: () => {
      setSource('')
      onChange()
    },
  })
  const sync = useMutation({ mutationFn: (id: string) => post(`/api/plugin-repos/${id}/sync`), onSettled: onChange })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/plugin-repos/${id}`), onSuccess: onChange })
  return (
    <Panel title={t('plugins.repositories')}>
      {repos.map((r) => (
        <div key={r.id} className="flex items-center gap-3 border-b border-line px-4 py-3">
          <div className="min-w-0 flex-1">
            <p className="truncate font-mono text-[13px]" title={r.source}>
              {r.name || r.source}
            </p>
            <p className={cx('truncate text-[12px]', r.error ? 'text-warn' : 'text-fg-3')} title={r.error ?? undefined}>
              {r.is_default ? t('plugins.official') : t('plugins.community')} · {r.error ? t('plugins.syncFailed') : t('plugins.synced', { ago: ago(r.synced_at) })}
            </p>
          </div>
          {isAdmin && (
            <button title={t('plugins.sync')} disabled={sync.isPending} onClick={() => sync.mutate(r.id)} className="hit cursor-pointer text-fg-3 hover:text-fg disabled:opacity-50">
              <RefreshCw size={14} className={cx(sync.isPending && sync.variables === r.id && 'animate-spin')} />
            </button>
          )}
          {r.is_default ? (
            <span title={t('plugins.officialLocked')} className="text-fg-3 opacity-50">
              <Lock size={14} />
            </span>
          ) : (
            isAdmin && (
              <button
                title={t('common.delete')}
                onClick={async () => (await askConfirm(t('plugins.removeConfirm', { repo: r.source }), t('common.delete'))) && remove.mutate(r.id)}
                className="cursor-pointer text-fg-3 hover:text-err"
              >
                <Trash2 size={14} />
              </button>
            )
          )}
        </div>
      ))}
      <div className="flex flex-col gap-3 p-4">
        <ErrorText error={sync.error ?? remove.error} />
        {isAdmin ? (
          <form
            className="flex flex-col gap-3"
            onSubmit={(e) => {
              e.preventDefault()
              if (source.trim()) add.mutate()
            }}
          >
            <label htmlFor="plugin-repo" className="text-[12px] text-fg-2">
              {t('plugins.addRepo')}
            </label>
            <div className="flex gap-2">
              <Input id="plugin-repo" mono value={source} onChange={(e) => setSource(e.target.value)} placeholder="owner/repo" className="min-w-0 flex-1" />
              <Button type="submit" variant="primary" disabled={!source.trim() || add.isPending}>
                {add.isPending ? t('plugins.adding') : t('common.add')}
              </Button>
            </div>
            <ErrorText error={add.error} />
            <p className="text-[12px] leading-[1.45] text-fg-3">{t('plugins.addRepoHint')}</p>
          </form>
        ) : (
          <p className="text-[12px] leading-[1.45] text-fg-3">{t('plugins.adminsAdd')}</p>
        )}
      </div>
    </Panel>
  )
}

/** Plugins installed for the whole organization: every agent has them. Admins change them. */
function OrgPlugins({ isAdmin, onChange }: { isAdmin: boolean; onChange: () => void }) {
  const { org } = useOrg()
  const list = useQuery({ queryKey: ['org-plugins', org.id], queryFn: () => api<InstalledPlugin[]>(`/api/orgs/${org.id}/plugins`) })
  const toggle = useMutation({ mutationFn: (p: InstalledPlugin) => patch(`/api/org-plugins/${p.id}`, { enabled: !p.enabled }), onSuccess: onChange })
  const upgrade = useMutation({ mutationFn: (p: InstalledPlugin) => post(`/api/org-plugins/${p.id}/update`), onSuccess: onChange })
  const remove = useMutation({ mutationFn: (p: InstalledPlugin) => del(`/api/org-plugins/${p.id}`), onSuccess: onChange })
  const [showing, setShowing] = useState<string | null>(null)
  const shown = list.data?.find((p) => p.id === showing)
  if (!list.data?.length) return null
  return (
    <Panel title={t('plugins.forOrganization')}>
      {list.data.map((p) => (
        <div key={p.id} className="flex flex-col gap-2 border-b border-line px-4 py-3">
          <div className="flex items-center gap-3">
            <div className="flex min-w-0 flex-1 flex-col gap-0.5">
              <div className="flex min-w-0 items-center gap-2">
                <span className={cx('truncate font-mono text-[13px]', !p.enabled && 'text-fg-3')}>{p.name}</span>
                {p.update && isAdmin && (
                  <button title={t('agentPlugins.update')} disabled={upgrade.isPending} onClick={() => upgrade.mutate(p)} className="flex shrink-0 cursor-pointer items-center gap-1 rounded-[4px] border border-run/50 px-1.5 py-[1px] font-mono text-[11px] text-run disabled:opacity-50">
                    <CircleArrowUp size={11} />
                    {upgrade.isPending && upgrade.variables?.id === p.id ? t('agentPlugins.updating') : p.update.version ? `v${p.update.version}` : t('agentPlugins.update')}
                  </button>
                )}
              </div>
              <span className="truncate text-[12px] text-fg-3">{[p.version && `v${p.version}`, ...offerTags(p)].filter(Boolean).join(' · ')}</span>
            </div>
            {p.api && (
              <Button size="sm" className={cx(isAdmin && apiNeedsSetup(p.api) && 'border-warn/50 text-warn')} title={apiNeedsSetup(p.api) ? t('pluginApi.needsComputer') : t('pluginApi.title', { name: p.name })} onClick={() => setShowing(p.id)}>
                API
              </Button>
            )}
            <Toggle checked={p.enabled} label={p.name} disabled={!isAdmin || toggle.isPending} onChange={() => toggle.mutate(p)} />
            {isAdmin && (
              <button title={t('common.delete')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('plugins.orgRemoveConfirm', { name: p.name }), t('common.delete'))) && remove.mutate(p)}>
                <Trash2 size={14} />
              </button>
            )}
          </div>
          {p.vars.map((v) => (
            <VarRow key={v.name} path={`/api/org-plugins/${p.id}`} canEdit={isAdmin} name={v.name} set={v.set} required={v.required} onSaved={onChange} />
          ))}
        </div>
      ))}
      <ErrorText error={toggle.error ?? upgrade.error ?? remove.error} />
      <p className="p-4 text-[12px] leading-[1.45] text-fg-3">{t('plugins.orgNote')}</p>
      {shown?.api && <PluginApiModal plugin={shown} api={shown.api} isAdmin={isAdmin} onChange={onChange} onClose={() => setShowing(null)} />}
    </Panel>
  )
}
