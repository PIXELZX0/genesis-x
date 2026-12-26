import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CircleArrowUp, KeyRound, Puzzle, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, del, patch, post, type Agent, type InstalledPlugin } from '../api'
import { t } from '../i18n'
import { askConfirm } from './dialogs'
import { Button, Empty, ErrorText, Input, Panel, Tag, Toggle, cx } from './ui'

/** The agent's Plugins tab: installed plugins, their settings, updates. */
export function AgentPlugins({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const nav = useNavigate()
  const key = ['plugins', agent.id]
  const list = useQuery({ queryKey: key, queryFn: () => api<InstalledPlugin[]>(`/api/agents/${agent.id}/plugins`) })
  const done = () => {
    qc.invalidateQueries({ queryKey: key })
    qc.invalidateQueries({ queryKey: ['agent', agent.id] })
    qc.invalidateQueries({ queryKey: ['plugin-repos'] })
  }
  const toggle = useMutation({ mutationFn: (p: InstalledPlugin) => patch(`/api/agents/${agent.id}/plugins/${p.id}`, { enabled: !p.enabled }), onSuccess: done })
  const upgrade = useMutation({ mutationFn: (p: InstalledPlugin) => post(`/api/agents/${agent.id}/plugins/${p.id}/update`), onSuccess: done })
  const remove = useMutation({ mutationFn: (p: InstalledPlugin) => del(`/api/agents/${agent.id}/plugins/${p.id}`), onSuccess: done })
  const browse = () => nav(`/plugins?agent=${agent.id}`)

  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-4">
        <p className="text-[12.5px] text-fg-3">{t('agentPlugins.hint')}</p>
        {agent.can_manage && (
          <Button icon={<Puzzle size={15} />} onClick={browse}>
            {t('agentPlugins.browse')}
          </Button>
        )}
      </div>
      <ErrorText error={toggle.error ?? upgrade.error ?? remove.error} />
      <Panel title={t('agentPlugins.installed')} action={<span className="font-mono text-[11px] text-fg-3">{list.data?.length ?? ''}</span>}>
        {list.isLoading && <p className="px-4 py-3 text-[13px] text-fg-3">{t('app.loading')}</p>}
        <ErrorText error={list.error} />
        {list.data?.length === 0 && (
          <Empty icon={<Puzzle size={26} />} title={t('agentPlugins.none')}>
            {t('agentPlugins.noneBody')}
          </Empty>
        )}
        {list.data?.map((p) => {
          // Installed for the whole organization: shown here, changed on the Plugins page.
          const own = p.scope !== 'org'
          const manage = !!agent.can_manage && own
          return (
            <div key={p.id} className="flex gap-4 border-b border-line px-4 py-4 last:border-b-0">
              <div className="pt-[1px]">
                <Toggle checked={p.enabled} label={p.name} disabled={!manage || toggle.isPending} onChange={() => toggle.mutate(p)} />
              </div>
              <div className="flex min-w-0 flex-1 flex-col gap-2">
                <div className="flex min-w-0 items-center gap-2">
                  <span className={cx('font-mono text-[13px] font-medium', !p.enabled && 'text-fg-3')}>{p.name}</span>
                  {p.version && <span className="font-mono text-[11px] text-fg-3">v{p.version}</span>}
                  <span className="truncate font-mono text-[11px] text-fg-3">· {p.source}</span>
                  {!own && <Tag>{t('agentPlugins.fromOrg')}</Tag>}
                </div>
                {!own && <p className="text-[12px] text-fg-3">{t('agentPlugins.fromOrgHint')}</p>}
                {p.description && <p className="text-[12.5px] text-fg-2">{p.description}</p>}
                <div className="flex flex-wrap gap-1">
                  {p.skills.map((s) => (
                    <span key={s.name} title={s.description}>
                      <Tag>{t('plugins.skillTag', { name: s.name })}</Tag>
                    </span>
                  ))}
                  {p.mcp.map((m) => (
                    <Tag key={m.name}>{t('plugins.mcpTag', { name: `${p.name}:${m.name}`, transport: m.transport })}</Tag>
                  ))}
                  {(p.channels ?? []).map((c) => (
                    <Tag key={c.name}>{t('plugins.channelTag', { name: c.title })}</Tag>
                  ))}
                  {p.api && <Tag>{t('plugins.apiTag')}</Tag>}
                  {(p.providers ?? []).map((m) => (
                    <Tag key={`provider-${m.name}`}>{t('plugins.providerTag', { name: m.title })}</Tag>
                  ))}
                  {(p.hooks ?? []).map((h, i) => (
                    <Tag key={`hook-${i}`}>{h.matcher ? t('plugins.hookTagFor', { event: h.event, matcher: h.matcher }) : t('plugins.hookTag', { event: h.event })}</Tag>
                  ))}
                </div>
                {p.vars.map((v) => (
                  <VarRow key={v.name} path={`/api/agents/${agent.id}/plugins/${p.id}`} canEdit={manage} name={v.name} set={v.set} required={v.required} onSaved={done} />
                ))}
              </div>
              <div className="flex shrink-0 items-start gap-3">
                {!own ? null : p.update ? (
                  manage && (
                    <Button size="sm" icon={<CircleArrowUp size={13} />} disabled={upgrade.isPending} onClick={() => upgrade.mutate(p)}>
                      {upgrade.isPending && upgrade.variables?.id === p.id ? t('agentPlugins.updating') : p.update.version ? t('agentPlugins.updateTo', { version: p.update.version }) : t('agentPlugins.update')}
                    </Button>
                  )
                ) : (
                  <span className="pt-[3px] text-[12px] text-fg-3">{p.repo_removed ? t('agentPlugins.repoRemoved') : t('agentPlugins.upToDate')}</span>
                )}
                {manage && (
                  <button title={t('common.delete')} className="cursor-pointer pt-[3px] text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('agentPlugins.removeConfirm', { name: p.name, agent: agent.name }), t('common.delete'))) && remove.mutate(p)}>
                    <Trash2 size={14} />
                  </button>
                )}
              </div>
            </div>
          )
        })}
      </Panel>
    </div>
  )
}

/** One of an installed plugin's values; `path` is the plugin's PATCH endpoint. */
export function VarRow({ path, canEdit, name, set, required, onSaved }: { path: string; canEdit: boolean; name: string; set: boolean; required: boolean; onSaved: () => void }) {
  const [editing, setEditing] = useState(false)
  const [value, setValue] = useState('')
  const save = useMutation({
    mutationFn: (v: string | null) => patch(path, { env: { [name]: v } }),
    onSuccess: () => {
      setEditing(false)
      setValue('')
      onSaved()
    },
  })
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2 text-[12px]">
        <KeyRound size={13} className={set ? 'text-ok' : required ? 'text-warn' : 'text-fg-3'} />
        <span className="font-mono">{name}</span>
        <span className="text-fg-3">{set ? t('agentPlugins.set') : required ? t('agentPlugins.notSet') : t('agentPlugins.notSetOptional')}</span>
        {canEdit && !editing && (
          <>
            <button className="cursor-pointer font-medium text-fg-2 hover:text-fg" onClick={() => setEditing(true)}>
              {set ? t('agentPlugins.change') : t('agentPlugins.setValue')}
            </button>
            {set && (
              <button className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => save.mutate(null)}>
                {t('agentPlugins.clear')}
              </button>
            )}
          </>
        )}
      </div>
      {editing && (
        <form
          className="flex max-w-[480px] gap-2"
          onSubmit={(e) => {
            e.preventDefault()
            if (value.trim()) save.mutate(value)
          }}
        >
          <Input aria-label={name} mono autoFocus type="password" autoComplete="off" value={value} onChange={(e) => setValue(e.target.value)} className="min-w-0 flex-1" />
          <Button size="sm" variant="primary" type="submit" disabled={!value.trim() || save.isPending}>
            {t('common.save')}
          </Button>
          <Button size="sm" type="button" onClick={() => setEditing(false)}>
            {t('common.cancel')}
          </Button>
        </form>
      )}
      <ErrorText error={save.error} />
    </div>
  )
}
