import { useQuery } from '@tanstack/react-query'
import { Download } from 'lucide-react'
import { useState } from 'react'
import { api, post, type Agent, type CatalogPlugin, type PluginRepo } from '../api'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'
import { Button, Checkbox, ErrorText, Field, Input, Modal, Tag, cx } from './ui'

/** Install a repository's plugin on one or more agents. */
export function InstallPluginModal({ repo, plugin: p, preselect, onClose, onDone }: { repo: PluginRepo; plugin: CatalogPlugin; preselect?: string; onClose: () => void; onDone: () => void }) {
  const { org } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const installed = new Set(p.installed_on.map((a) => a.id))
  const [picked, setPicked] = useState<Set<string>>(() => new Set(preselect && !installed.has(preselect) ? [preselect] : []))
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
          <Button variant="primary" icon={<Download size={14} />} disabled={picked.size === 0 || busy} onClick={install}>
            {busy ? t('plugins.installing') : tr('plugins.installOn', picked.size === 1 ? 'one' : 'other', { n: picked.size })}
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
          {(p.hooks ?? []).map((h, i) => (
            <Tag key={`hook-${i}`}>{h.matcher ? t('plugins.hookTagFor', { event: h.event, matcher: h.matcher }) : t('plugins.hookTag', { event: h.event })}</Tag>
          ))}
        </div>
        {p.external && <p className="text-[12px] text-fg-3">{t('plugins.externalHint', { source: p.external })}</p>}
        {(p.hooks ?? []).length > 0 && <p className="text-[12px] text-fg-3">{t('plugins.hooksHint')}</p>}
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
      <Field label={t('nav.agents')}>
        <div className="max-h-[220px] overflow-y-auto rounded-ui border border-line">
          {agents.isLoading && <p className="px-3 py-2 text-[13px] text-fg-3">{t('app.loading')}</p>}
          {agents.data && manageable.length === 0 && <p className="px-3 py-2 text-[13px] text-fg-3">{t('plugins.noAgents')}</p>}
          {manageable.map((a) => {
            const has = installed.has(a.id)
            return (
              <label key={a.id} className={cx('flex items-center gap-3 border-b border-line px-3 py-2 last:border-b-0', has ? 'opacity-60' : 'cursor-pointer hover:bg-raised')}>
                {has ? <span className="size-[16px]" /> : <Checkbox checked={picked.has(a.id)} onChange={(v) => toggle(a.id, v)} />}
                <span className="truncate font-mono text-[13px]">{a.name}</span>
                <span className="ml-auto text-[12px] text-fg-3">{has ? t('plugins.alreadyInstalled') : a.description}</span>
              </label>
            )
          })}
        </div>
      </Field>
      {p.vars.map((v) => (
        <Field key={v.name} label={v.name + (v.required ? '' : ` (${t('plugins.optional')})`)} hint={t('plugins.varHint', { servers: p.mcp.map((m) => m.name).join(', ') })}>
          <Input mono type="password" autoComplete="off" value={env[v.name] ?? ''} onChange={(e) => setEnv({ ...env, [v.name]: e.target.value })} />
        </Field>
      ))}
      {errors.map((e) => (
        <ErrorText key={e} error={e} />
      ))}
    </Modal>
  )
}
