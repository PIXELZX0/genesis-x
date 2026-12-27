import { useMutation, useQueries, useQuery } from '@tanstack/react-query'
import { CircleArrowUp, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, type Agent, type CatalogPlugin, type InstalledPlugin, type PluginRepo } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { VarRow } from './AgentPlugins'
import { installsForOrg } from './InstallPlugin'
import { PluginApiModal, apiNeedsSetup } from './PluginApi'
import { askConfirm } from './dialogs'
import { Button, ErrorText, Modal, Toggle, cx } from './ui'

/** Settings of a plugin that is installed: the organization's copy and those of single agents. */
export function PluginSettingsModal({ repo, plugin: p, onInstall, onChange, onClose }: { repo: PluginRepo; plugin: CatalogPlugin; onInstall: () => void; onChange: () => void; onClose: () => void }) {
  const { org, isAdmin } = useOrg()
  const [api_, setApi] = useState(false)
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const orgList = useQuery({ queryKey: ['org-plugins', org.id], queryFn: () => api<InstalledPlugin[]>(`/api/orgs/${org.id}/plugins`), enabled: !!p.installed_for_org })
  const lists = useQueries({ queries: p.installed_on.map((a) => ({ queryKey: ['plugins', a.id], queryFn: () => api<InstalledPlugin[]>(`/api/agents/${a.id}/plugins`) })) })
  const mine = (x: InstalledPlugin) => x.repo_id === repo.id && x.name === p.name
  const orgCopy = p.installed_for_org ? orgList.data?.find(mine) : undefined
  // A plugin that is the organization's has nowhere else to go once it is there.
  const { orgOnly, forOrg } = installsForOrg(p, isAdmin)
  const more = forOrg ? isAdmin && !p.installed_for_org : !orgOnly
  const loading = (p.installed_for_org && orgList.isLoading) || lists.some((l) => l.isLoading)

  if (api_ && orgCopy?.api) return <PluginApiModal plugin={orgCopy} api={orgCopy.api} isAdmin={isAdmin} onChange={onChange} onClose={() => setApi(false)} />
  return (
    <Modal
      title={t('plugins.settingsTitle', { name: p.name })}
      subtitle={`${repo.source}${p.version ? ` · v${p.version}` : ''}`}
      onClose={onClose}
      width={560}
      footer={
        <>
          {more && <Button onClick={onInstall}>{t(forOrg ? 'plugins.installForOrg' : 'plugins.installMore', { org: org.name })}</Button>}
          <Button variant="primary" onClick={onClose}>
            {t('common.done')}
          </Button>
        </>
      }
    >
      {p.description && <p className="text-[13px] leading-[1.45] text-fg-2">{p.description}</p>}
      {loading && <p className="text-[13px] text-fg-3">{t('app.loading')}</p>}
      <ErrorText error={orgList.error ?? lists.find((l) => l.error)?.error} />
      <div className="rounded-ui border border-line empty:hidden">
        {orgCopy && (
          <Copy
            plugin={orgCopy}
            title={t('plugins.forOrg')}
            path={`/api/org-plugins/${orgCopy.id}`}
            canEdit={isAdmin}
            confirm={t('plugins.orgRemoveConfirm', { name: p.name })}
            onChange={onChange}
            onApi={orgCopy.api ? () => setApi(true) : undefined}
          />
        )}
        {p.installed_on.map((a, i) => {
          const copy = lists[i]?.data?.find((x) => mine(x) && x.scope !== 'org')
          return (
            copy && (
              <Copy
                key={a.id}
                plugin={copy}
                title={a.name}
                path={`/api/agents/${a.id}/plugins/${copy.id}`}
                canEdit={!!agents.data?.find((x) => x.id === a.id)?.can_manage}
                confirm={t('agentPlugins.removeConfirm', { name: p.name, agent: a.name })}
                onChange={onChange}
              />
            )
          )
        })}
      </div>
    </Modal>
  )
}

/** One installed copy: on or off, its version, its values. */
function Copy({ plugin: p, title, path, canEdit, confirm, onChange, onApi }: { plugin: InstalledPlugin; title: string; path: string; canEdit: boolean; confirm: string; onChange: () => void; onApi?: () => void }) {
  const toggle = useMutation({ mutationFn: () => patch(path, { enabled: !p.enabled }), onSuccess: onChange })
  const upgrade = useMutation({ mutationFn: () => post(`${path}/update`), onSuccess: onChange })
  const remove = useMutation({ mutationFn: () => del(path), onSuccess: onChange })
  return (
    <div className="flex flex-col gap-2 border-b border-line px-4 py-3 last:border-b-0">
      <div className="flex items-center gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className={cx('truncate text-[13.5px]', !p.enabled && 'text-fg-3')}>{title}</span>
          <span className="truncate font-mono text-[11.5px] text-fg-3">{[p.version && `v${p.version}`, p.repo_removed ? t('agentPlugins.repoRemoved') : !p.update && t('agentPlugins.upToDate')].filter(Boolean).join(' · ')}</span>
        </div>
        {p.update && canEdit && (
          <Button size="sm" icon={<CircleArrowUp size={13} />} disabled={upgrade.isPending} onClick={() => upgrade.mutate()}>
            {upgrade.isPending ? t('agentPlugins.updating') : p.update.version ? t('agentPlugins.updateTo', { version: p.update.version }) : t('agentPlugins.update')}
          </Button>
        )}
        {onApi && (
          <Button size="sm" className={cx(canEdit && apiNeedsSetup(p.api) && 'border-warn/50 text-warn')} title={apiNeedsSetup(p.api) ? t('pluginApi.needsComputer') : t('pluginApi.title', { name: p.name })} onClick={onApi}>
            API
          </Button>
        )}
        <Toggle checked={p.enabled} label={title} disabled={!canEdit || toggle.isPending} onChange={() => toggle.mutate()} />
        {canEdit && (
          <button title={t('common.delete')} disabled={remove.isPending} className="hit cursor-pointer text-fg-3 hover:text-err disabled:opacity-50" onClick={async () => (await askConfirm(confirm, t('common.delete'))) && remove.mutate()}>
            <Trash2 size={14} />
          </button>
        )}
      </div>
      {p.vars.map((v) => (
        <VarRow key={v.name} path={path} canEdit={canEdit} name={v.name} set={v.set} required={v.required} onSaved={onChange} />
      ))}
      <ErrorText error={toggle.error ?? upgrade.error ?? remove.error} />
    </div>
  )
}
