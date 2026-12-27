import { useQuery } from '@tanstack/react-query'
import { AtSign, Download, KeyRound, Palette, Webhook } from 'lucide-react'
import { useState } from 'react'
import { api, post, type Agent, type CatalogPlugin, type PluginRepo } from '../api'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'
import { Button, Checkbox, ErrorText, Field, Input, Modal, Tag, cx } from './ui'

/** Whether a plugin works only from the organization's copy, and whether installing it here goes to the whole organization.
 *  A channel also works from an agent's own copy, which is all someone who is no admin can install. */
export function installsForOrg(p: CatalogPlugin, isAdmin: boolean) {
  const orgOnly = (p.providers ?? []).length > 0 || !!p.api || !!p.panel
  const global = orgOnly || (p.channels ?? []).length > 0
  return { orgOnly, global, forOrg: global && (isAdmin || orgOnly) }
}

/** Install a repository's plugin on one or more agents, or (admins) for the whole organization.
 *  Plugins with accounts, such as Matrix, model providers, an API or something for the panel
 *  are the organization's: they go to all of it without asking where. */
export function InstallPluginModal({ repo, plugin: p, preselect, onClose, onDone }: { repo: PluginRepo; plugin: CatalogPlugin; preselect?: string; onClose: () => void; onDone: () => void }) {
  const { org, isAdmin } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const installed = new Set(p.installed_on.map((a) => a.id))
  const [picked, setPicked] = useState<Set<string>>(() => new Set(preselect && !installed.has(preselect) ? [preselect] : []))
  const { global, forOrg } = installsForOrg(p, isAdmin)
  const [chosen, setScope] = useState<'org' | 'agents'>('agents')
  const scope = forOrg ? 'org' : chosen
  const blocked = scope === 'org' && (!isAdmin || !!p.installed_for_org)
  const [env, setEnv] = useState<Record<string, string>>({})
  const [busy, setBusy] = useState(false)
  const [errors, setErrors] = useState<string[]>([])
  const manageable = (agents.data ?? []).filter((a) => a.can_manage !== false)

  async function install() {
    setBusy(true)
    setErrors([])
    const failed: string[] = []
    const left = new Set<string>()
    const values = Object.fromEntries(Object.entries(env).filter(([, v]) => v.trim()))
    if (scope === 'org') {
      try {
        await post(`/api/orgs/${org.id}/plugins`, { repo_id: repo.id, plugin: p.name, env: values })
        onDone()
      } catch (e) {
        setErrors([(e as Error).message])
      }
      setBusy(false)
      return
    }
    for (const id of picked) {
      try {
        await post(`/api/agents/${id}/plugins`, { repo_id: repo.id, plugin: p.name, env: values })
      } catch (e) {
        const name = agents.data?.find((a) => a.id === id)?.name ?? id
        failed.push(`${name}: ${(e as Error).message}`)
        left.add(id)
      }
    }
    setBusy(false)
    if (failed.length) {
      setErrors(failed)
      setPicked(left)
    } else onDone()
  }

  const toggle = (id: string, on: boolean) => {
    const next = new Set(picked)
    if (on) next.add(id)
    else next.delete(id)
    setPicked(next)
  }

  return (
    <Modal
      title={t('plugins.installTitle', { name: p.name })}
      subtitle={`${repo.source}${p.version ? ` · v${p.version}` : ''}`}
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" icon={<Download size={14} />} disabled={blocked || (scope === 'agents' && picked.size === 0) || busy} onClick={install}>
            {busy ? t('plugins.installing') : scope === 'org' ? t('plugins.installForOrg', { org: org.name }) : tr('plugins.installOn', picked.size === 1 ? 'one' : 'other', { n: picked.size })}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-2">
        {p.description && <p className="text-[13px] leading-[1.45] text-fg-2">{p.description}</p>}
        <div className="flex flex-wrap gap-1">
          {p.skills.map((s) => (
            <span key={s.name} title={s.description}>
              <Tag>{t('plugins.skillTag', { name: s.name })}</Tag>
            </span>
          ))}
          {p.mcp.map((m) => (
            <Tag key={m.name}>{t('plugins.mcpTag', { name: m.name, transport: m.transport })}</Tag>
          ))}
          {(p.channels ?? []).map((c) => (
            <Tag key={c.name}>{t('plugins.channelTag', { name: c.title })}</Tag>
          ))}
          {(p.providers ?? []).map((m) => (
            <Tag key={`provider-${m.name}`}>{t('plugins.providerTag', { name: m.title })}</Tag>
          ))}
          {p.api && (
            <span title={p.api.routes.map((r) => `${r.method} ${r.path}`).join('\n')}>
              <Tag>{t('plugins.apiTag')}</Tag>
            </span>
          )}
          {(p.panel?.themes ?? []).map((x) => (
            <Tag key={`theme-${x.name}`}>{t('plugins.themeTag', { name: x.title })}</Tag>
          ))}
          {(p.panel?.pages ?? []).map((x) => (
            <Tag key={`page-${x.name}`}>{t('plugins.pageTag', { name: x.title })}</Tag>
          ))}
          {(p.hooks ?? []).map((h, i) => (
            <Tag key={`hook-${i}`}>{h.matcher ? t('plugins.hookTagFor', { event: h.event, matcher: h.matcher }) : t('plugins.hookTag', { event: h.event })}</Tag>
          ))}
        </div>
        {p.external && <p className="text-[12px] text-fg-3">{t('plugins.externalHint', { source: p.external })}</p>}
        {(p.hooks ?? []).length > 0 && <p className="text-[12px] text-fg-3">{t('plugins.hooksHint')}</p>}
        {!!p.panel?.changes.length && <p className="text-[12px] text-fg-3">{t('plugins.changesHint', { pages: p.panel.changes.map((x) => (x === '*' ? t('themes.allPages') : x)).join(', ') })}</p>}
        {(p.author || p.homepage) && (
          <p className="text-[12px] text-fg-3">
            {p.author}
            {p.author && p.homepage && ' · '}
            {p.homepage && (
              <a href={p.homepage} target="_blank" rel="noreferrer" className="hover:text-fg-2">
                {p.homepage}
              </a>
            )}
          </p>
        )}
      </div>
      {isAdmin && !global && (
        <Field group label={t('plugins.installFor')}>
          <div className="flex flex-col gap-1.5">
            <Choice on={scope === 'org'} disabled={p.installed_for_org} title={t('plugins.forOrg')} sub={p.installed_for_org ? t('plugins.forOrgDone') : t('plugins.forOrgSub', { org: org.name })} onPick={() => setScope('org')} />
            <Choice on={scope === 'agents'} title={t('plugins.forAgents')} sub={t('plugins.forAgentsSub')} onPick={() => setScope('agents')} />
          </div>
        </Field>
      )}
      {scope === 'agents' && (
        <Field group label={t('nav.agents')}>
          <div className="max-h-[220px] overflow-y-auto rounded-ui border border-line">
            {agents.isLoading && <p className="px-3 py-2 text-[13px] text-fg-3">{t('app.loading')}</p>}
            {agents.data && manageable.length === 0 && <p className="px-3 py-2 text-[13px] text-fg-3">{t('plugins.noAgents')}</p>}
            {manageable.map((a) => {
              const has = installed.has(a.id)
              return (
                <label key={a.id} className={cx('flex items-center gap-3 border-b border-line px-3 py-2 last:border-b-0', has ? 'opacity-60' : 'cursor-pointer hover:bg-raised')}>
                  {has ? <span className="size-[16px]" /> : <Checkbox checked={picked.has(a.id)} label={a.name} onChange={(v) => toggle(a.id, v)} />}
                  <span className="truncate font-mono text-[13px]">{a.name}</span>
                  <span className="ml-auto text-[12px] text-fg-3">{has ? t('plugins.alreadyInstalled') : a.description}</span>
                </label>
              )
            })}
          </div>
        </Field>
      )}
      {global && blocked && <p className="text-[13px] text-fg-2">{t(p.installed_for_org ? 'plugins.forOrgDone' : 'plugins.orgAdmins')}</p>}
      {(p.channels ?? []).slice(0, 1).map((c) => (
        <p key={c.name} className="flex items-center gap-2 text-[12px] text-fg-3">
          <AtSign size={14} className="shrink-0" />
          {t('plugins.accountNext', { name: c.title })}
        </p>
      ))}
      {(p.providers ?? []).length > 0 && (
        <p className="flex items-center gap-2 text-[12px] text-fg-3">
          <KeyRound size={14} className="shrink-0" />
          {t('plugins.providerNext', { name: p.providers!.map((m) => m.title).join(', ') })}
        </p>
      )}
      {p.api && (
        <p className="flex items-center gap-2 text-[12px] text-fg-3">
          <Webhook size={14} className="shrink-0" />
          {t(p.api.needs_computer ? 'plugins.apiNextComputer' : 'plugins.apiNext')}
        </p>
      )}
      {p.panel && (
        <p className="flex items-center gap-2 text-[12px] text-fg-3">
          <Palette size={14} className="shrink-0" />
          {t('plugins.panelNext')}
        </p>
      )}
      {p.vars.map((v) => (
        <Field key={v.name} label={v.name + (v.required ? '' : ` (${t('plugins.optional')})`)} hint={p.mcp.length ? t('plugins.varHint', { servers: p.mcp.map((m) => m.name).join(', ') }) : t('plugins.varHintPlain')}>
          <Input mono type="password" autoComplete="off" value={env[v.name] ?? ''} onChange={(e) => setEnv({ ...env, [v.name]: e.target.value })} />
        </Field>
      ))}
      {errors.map((e) => (
        <ErrorText key={e} error={e} />
      ))}
    </Modal>
  )
}

function Choice({ on, disabled, title, sub, onPick }: { on: boolean; disabled?: boolean; title: string; sub: string; onPick: () => void }) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={on}
      disabled={disabled}
      onClick={onPick}
      className={cx('flex w-full items-start gap-3 rounded-ui border px-3.5 py-3 text-left', on ? 'border-line-strong bg-raised' : 'border-line', disabled ? 'cursor-default opacity-50' : 'cursor-pointer hover:bg-raised')}
    >
      <span className={cx('mt-[2px] flex size-4 shrink-0 items-center justify-center rounded-full border', on ? 'border-fg' : 'border-line-strong')}>{on && <span className="size-2 rounded-full bg-fg" />}</span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className={cx('text-[13.5px]', on && 'font-medium')}>{title}</span>
        <span className="text-[12px] leading-[1.4] text-fg-3">{sub}</span>
      </span>
    </button>
  )
}
