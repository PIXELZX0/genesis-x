import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Eye, EyeOff, Fingerprint, KeyRound, Lock, Plus, RefreshCw, Trash2 } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { api, del, patch, post, put, type Agent, type VaultItem } from '../api'
import { AgentCharacter } from '../components/Character'
import { Choice } from '../components/Choice'
import { Page } from '../components/Page'
import { LockButton, VaultGate, useVaultLock } from '../components/VaultGate'
import { Button, Tick, CopyButton, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, SearchBox, Tag, Td, Textarea, Th, cx, Table, RowLink } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t } from '../i18n'

export const vaultKey = (org: string) => ['vault', org]

export function useVault() {
  const { org } = useOrg()
  return useQuery({ queryKey: vaultKey(org.id), queryFn: () => api<VaultItem[]>(`/api/orgs/${org.id}/vault`) })
}

export function KindIcon({ item, size = 15 }: { item: Pick<VaultItem, 'kind' | 'passkeys'>; size?: number }) {
  if (item.kind === 'api_key') return <KeyRound size={size} />
  if (item.passkeys?.length) return <Fingerprint size={size} />
  return <Lock size={size} />
}

export function scopeLabel(i: Pick<VaultItem, 'scope' | 'team_name'>) {
  return i.scope === 'team' ? i.team_name ?? t('vault.scope.team') : t(i.scope === 'personal' ? 'vault.scope.personal' : 'vault.scope.org')
}

export default function Vault() {
  const lock = useVaultLock()
  if (lock.data?.unlocked) return <VaultItems />
  return (
    <Page>
      <PageHeader title={t('nav.vault')} subtitle={t('vault.subtitle')} />
      <VaultGate>{null}</VaultGate>
    </Page>
  )
}

function VaultItems() {
  const items = useVault()
  const [q, setQ] = useState('')
  const [open, setOpen] = useState<VaultItem | 'new' | null>(null)
  const shown = useMemo(() => {
    const s = q.trim().toLowerCase()
    return (items.data ?? []).filter((i) => !s || [i.name, i.username ?? '', ...(i.sites ?? [])].some((v) => v.toLowerCase().includes(s)))
  }, [items.data, q])

  return (
    <Page>
      <PageHeader
        title={t('nav.vault')}
        subtitle={t('vault.subtitle')}
        actions={
          <>
            <LockButton />
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setOpen('new')}>
              {t('vault.new')}
            </Button>
          </>
        }
      />
      {!!items.data?.length && <SearchBox value={q} onChange={setQ} placeholder={t('vault.search')} className="mt-6 w-[320px]" />}
      <Panel className="mt-4">
        {items.data?.length === 0 ? (
          <Empty icon={<Lock size={26} />} title={t('vault.none')}>
            {t('vault.noneBody')}
          </Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('col.name')}</Th>
                <Th className="w-[220px]">{t('col.sites')}</Th>
                <Th className="w-[130px]">{t('col.scope2')}</Th>
                <Th className="w-[200px]">{t('col.agents')}</Th>
                <Th className="w-[110px]">{t('col.lastUsed')}</Th>
              </tr>
            </thead>
            <tbody>
              {shown.map((i) => (
                <tr key={i.id} className="cursor-pointer hover:bg-raised/40" onClick={() => setOpen(i)}>
                  <Td>
                    <div className="flex min-w-0 items-center gap-3">
                      <span className="flex size-8 shrink-0 items-center justify-center rounded-ui border border-line text-fg-2">
                        <KindIcon item={i} />
                      </span>
                      <div className="min-w-0">
                        <p className="truncate text-[14px]">
                          <RowLink onClick={() => setOpen(i)}>{i.name}</RowLink>
                        </p>
                        <p className="truncate font-mono text-[11.5px] text-fg-3">
                          {i.kind === 'api_key'
                            ? `$${i.env_name}`
                            : [i.username, i.has_secret && t('vault.password').toLowerCase(), i.has_totp && 'TOTP', i.passkeys?.length && `${i.passkeys.length} passkey`].filter(Boolean).join(' · ')}
                        </p>
                      </div>
                    </div>
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">{i.sites?.length ? i.sites.join(', ') : <span className="text-fg-3">{i.kind === 'login' ? t('vault.noSite') : '—'}</span>}</Td>
                  <Td>
                    <Tag>{scopeLabel(i)}</Tag>
                  </Td>
                  <Td className="truncate text-[13px] text-fg-2">{i.agents?.map((a) => a.name).join(', ') || <span className="text-fg-3">—</span>}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{i.last_used_at ? t('time.ago', { t: ago(i.last_used_at) }) : t('time.never')}</Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
      {open && <ItemModal item={open === 'new' ? null : open} onClose={() => setOpen(null)} />}
    </Page>
  )
}

/** Agents the signed-in person may give items to. */
function useManagedAgents() {
  const { org } = useOrg()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  return (agents.data ?? []).filter((a) => a.can_manage)
}

function ItemModal({ item, onClose }: { item: VaultItem | null; onClose: () => void }) {
  const { org, can } = useOrg()
  const qc = useQueryClient()
  const agents = useManagedAgents()
  const ro = !!item && !item.can_manage
  const [kind, setKind] = useState<VaultItem['kind']>(item?.kind ?? 'login')
  const [scope, setScope] = useState<VaultItem['scope']>(item?.scope ?? 'personal')
  const [teamId, setTeamId] = useState(item?.team_id ?? org.teams[0]?.id ?? '')
  const [name, setName] = useState(item?.name ?? '')
  const [username, setUsername] = useState(item?.username ?? '')
  const [secret, setSecret] = useState('')
  const [totp, setTotp] = useState('')
  const [sites, setSites] = useState((item?.sites ?? []).join('\n'))
  const [env, setEnv] = useState(item?.env_name ?? '')
  const [notes, setNotes] = useState(item?.notes ?? '')
  const [granted, setGranted] = useState<string[]>(item?.agents?.map((a) => a.id) ?? [])
  const done = () => {
    qc.invalidateQueries({ queryKey: vaultKey(org.id) })
    qc.invalidateQueries({ queryKey: ['agent-vault'] })
    onClose()
  }
  const save = useMutation({
    mutationFn: async () => {
      const body: Record<string, unknown> = {
        name,
        username,
        sites: sites.split(/[\n,]/).map((s) => s.trim()).filter(Boolean),
        notes,
        scope,
        team_id: scope === 'team' ? teamId : null,
      }
      if (kind === 'api_key') body.env_name = env
      if (secret || !item) body.secret = secret
      if (totp || !item) body.totp = totp
      if (!item) return post(`/api/orgs/${org.id}/vault`, { ...body, kind, agents: granted })
      await patch(`/api/vault/${item.id}`, body)
      const before = item.agents?.map((a) => a.id).sort().join()
      if (before !== [...granted].sort().join()) await put(`/api/vault/${item.id}/agents`, { agents: granted })
    },
    onSuccess: done,
  })
  const remove = useMutation({ mutationFn: () => del(`/api/vault/${item!.id}`), onSuccess: done })
  const manageable = [...agents, ...(item?.agents ?? []).filter((a) => !agents.some((m) => m.id === a.id))]
  const noSite = kind === 'login' && !sites.trim()

  return (
    <Modal
      title={item ? item.name : t('vault.newTitle')}
      subtitle={item ? [t(kind === 'login' ? 'vault.kind.login' : 'vault.kind.api_key'), scopeLabel(item), item.created_by_agent?.name ? t('vault.savedBy', { name: item.created_by_agent.name }) : item.created_by && t('vault.savedBy', { name: item.created_by })].filter(Boolean).join(' · ') : undefined}
      onClose={onClose}
      width={620}
      footer={
        ro ? (
          <Button onClick={onClose}>{t('common.close')}</Button>
        ) : (
          <>
            {item && (
              <Button variant="danger" className="mr-auto" icon={<Trash2 size={14} />} onClick={() => confirm(t('vault.deleteConfirm', { name: item.name })) && remove.mutate()}>
                {t('common.delete')}
              </Button>
            )}
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button variant="primary" disabled={!name.trim() || (kind === 'api_key' && !item && !secret) || save.isPending} onClick={() => save.mutate()}>
              {item ? t('common.save') : t('vault.create')}
            </Button>
          </>
        )
      }
    >
      {ro && <p className="text-[13px] text-fg-2">{t('vault.manageOnly')}</p>}
      {!item && (
        <Field group label={t('vault.kind')}>
          <div className="flex gap-3">
            <Choice title={t('vault.kind.login')} sub={t('vault.kind.loginSub')} active={kind === 'login'} onClick={() => setKind('login')} />
            <Choice title={t('vault.kind.api_key')} sub={t('vault.kind.apiKeySub')} active={kind === 'api_key'} onClick={() => setKind('api_key')} />
          </div>
        </Field>
      )}
      <Field label={t('common.name')}>
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={kind === 'login' ? 'GitHub' : 'OpenAI'} disabled={ro} autoFocus={!item} />
      </Field>
      {kind === 'login' ? (
        <>
          <Field label={t('vault.username')}>
            <Input value={username} onChange={(e) => setUsername(e.target.value)} placeholder="me@example.com" disabled={ro} autoComplete="off" />
          </Field>
          <SecretField item={item} label={t('vault.password')} value={secret} onChange={setSecret} disabled={ro} generate />
          <Field label={t('vault.totp')} hint={item?.has_totp ? t('vault.keep') : t('vault.totpHint')}>
            <Input value={totp} onChange={(e) => setTotp(e.target.value)} placeholder={t('vault.totpPh')} disabled={ro} mono autoComplete="off" />
          </Field>
          {item?.has_totp && item.can_manage && <TotpCode id={item.id} />}
          <Field label={t('vault.sites')} hint={noSite && (item?.has_secret || secret) ? <span className="text-warn">{t('vault.noSiteWarn')}</span> : t('vault.sitesHint')}>
            <Textarea value={sites} onChange={(e) => setSites(e.target.value)} placeholder={t('vault.sitesPh')} disabled={ro} className="min-h-[64px] font-mono text-[13px]" />
          </Field>
        </>
      ) : (
        <>
          <SecretField item={item} label={t('vault.apiKey')} value={secret} onChange={setSecret} disabled={ro} />
          <Field label={t('vault.envName')} hint={t('vault.envHint')}>
            <Input value={env} onChange={(e) => setEnv(e.target.value.toUpperCase().replace(/[^A-Z0-9_]/g, '_'))} placeholder={name ? name.toUpperCase().replace(/[^A-Z0-9]+/g, '_').replace(/^_|_$/g, '') : 'OPENAI_API_KEY'} disabled={ro} mono />
          </Field>
        </>
      )}
      {item?.kind === 'login' && <Passkeys item={item} />}
      {!ro && (
        <Field label={t('vault.scope')} hint={t('vault.scopeHint')}>
          <div className="flex gap-3">
            <Choice title={t('vault.scope.personal')} sub={t('vault.scope.personalSub')} active={scope === 'personal'} onClick={() => setScope('personal')} />
            {((org.teams.length > 0 && can('vault.create')) || item?.scope === 'team') && <Choice title={t('vault.scope.team')} sub={t('vault.scope.teamSub')} active={scope === 'team'} onClick={() => setScope('team')} />}
            {(can('vault.manage') || item?.scope === 'org') && <Choice title={t('vault.scope.org')} sub={t('vault.scope.orgSub')} active={scope === 'org'} onClick={() => setScope('org')} />}
          </div>
          {scope === 'team' && (
            <select value={teamId} onChange={(e) => setTeamId(e.target.value)} className="mt-2 h-[34px] w-full rounded-ui border border-line-strong bg-transparent px-3 text-[14px] [&>option]:bg-surface">
              {org.teams.map((tm) => (
                <option key={tm.id} value={tm.id}>
                  {tm.name}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}
      {!ro && (
        <Field group label={t('vault.agents')}>
          {manageable.length === 0 ? (
            <p className="text-[13px] text-fg-3">{t('vault.agentsNone')}</p>
          ) : (
            <div className="flex flex-wrap gap-2">
              {manageable.map((a) => {
                const on = granted.includes(a.id)
                return (
                  <button
                    key={a.id}
                    type="button"
                    role="checkbox"
                    aria-checked={on}
                    onClick={() => setGranted(on ? granted.filter((g) => g !== a.id) : [...granted, a.id])}
                    className={cx('flex cursor-pointer items-center gap-2 rounded-ui border px-2.5 py-1.5 text-[13px]', on ? 'border-ink text-fg' : 'border-line-strong text-fg-2 hover:border-fg-3')}
                  >
                    <Tick checked={on} />
                    <AgentCharacter id={a.id} size={20} /> {a.name}
                  </button>
                )
              })}
            </div>
          )}
        </Field>
      )}
      <Field label={t('vault.notes')}>
        <Textarea value={notes} onChange={(e) => setNotes(e.target.value)} disabled={ro} className="min-h-[56px]" />
      </Field>
      <ErrorText error={save.error || remove.error} />
    </Modal>
  )
}

/** A password or key: typed in, generated, or the stored one shown on request (audited). */
function SecretField({ item, label, value, onChange, disabled, generate }: { item: VaultItem | null; label: string; value: string; onChange: (v: string) => void; disabled?: boolean; generate?: boolean }) {
  const [visible, setVisible] = useState(false)
  const reveal = useMutation({ mutationFn: () => post<{ secret: string }>(`/api/vault/${item!.id}/reveal`, { field: 'secret' }) })
  const stored = item?.has_secret && item.can_manage
  const shownStored = reveal.data?.secret
  return (
    <Field group label={label} hint={item?.has_secret ? (shownStored ? t('vault.shownLogged') : t('vault.keep')) : undefined}>
      <div className="flex gap-2">
        <Input
          aria-label={label}
          type={visible ? 'text' : 'password'}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          placeholder={item?.has_secret ? '••••••••••••' : ''}
          disabled={disabled}
          mono
          autoComplete="new-password"
        />
        {generate && !disabled && (
          <Button type="button" icon={<RefreshCw size={14} />} onClick={() => (onChange(randomPassword()), setVisible(true))}>
            {t('vault.generate')}
          </Button>
        )}
        <Button type="button" variant="ghost" title={visible ? t('vault.hide') : t('vault.show')} onClick={() => setVisible(!visible)} disabled={!value}>
          {visible ? <EyeOff size={15} /> : <Eye size={15} />}
        </Button>
      </div>
      {stored && !value && (
        <div className="mt-2 flex items-center gap-2">
          {shownStored ? (
            <>
              <code className="min-w-0 flex-1 rounded-ui border border-line bg-bg px-3 py-1.5 font-mono text-[12.5px] break-all">{shownStored}</code>
              <CopyButton value={shownStored} />
              <Button size="sm" variant="ghost" onClick={() => reveal.reset()}>
                {t('vault.hide')}
              </Button>
            </>
          ) : (
            <Button size="sm" variant="ghost" icon={<Eye size={13} />} onClick={() => reveal.mutate()} disabled={reveal.isPending}>
              {t('vault.show')}
            </Button>
          )}
        </div>
      )}
      <ErrorText error={reveal.error} />
    </Field>
  )
}

function randomPassword(len = 20) {
  const sets = ['abcdefghijkmnopqrstuvwxyz', 'ABCDEFGHJKLMNPQRSTUVWXYZ', '23456789', '-_.!@#%+=']
  const all = sets.join('')
  const pick = (s: string) => s[crypto.getRandomValues(new Uint32Array(1))[0] % s.length]
  const out = sets.map(pick)
  while (out.length < len) out.push(pick(all))
  for (let i = out.length - 1; i > 0; i--) {
    const j = crypto.getRandomValues(new Uint32Array(1))[0] % (i + 1)
    ;[out[i], out[j]] = [out[j], out[i]]
  }
  return out.join('')
}

/** The current one-time code, refreshed when it runs out. */
function TotpCode({ id }: { id: string }) {
  const [on, setOn] = useState(false)
  const code = useQuery({
    queryKey: ['vault-totp', id],
    queryFn: () => post<{ code: string; expires_in: number }>(`/api/vault/${id}/reveal`, { field: 'totp' }),
    enabled: on,
    refetchInterval: (q) => (q.state.data ? q.state.data.expires_in * 1000 + 300 : false),
    gcTime: 0,
  })
  const [left, setLeft] = useState(0)
  useEffect(() => {
    if (!code.data) return
    setLeft(code.data.expires_in)
    const h = setInterval(() => setLeft((l) => Math.max(0, l - 1)), 1000)
    return () => clearInterval(h)
  }, [code.data])
  if (!on)
    return (
      <Button size="sm" variant="ghost" className="-mt-2 self-start" icon={<Eye size={13} />} onClick={() => setOn(true)}>
        {t('vault.showCode')}
      </Button>
    )
  return (
    <div className="-mt-2 flex items-center gap-3">
      <span className="text-[13px] text-fg-2">{t('vault.code')}</span>
      <code className="font-mono text-[18px] tracking-[0.2em]">{code.data?.code ?? '······'}</code>
      {code.data && <span className="font-mono text-[11.5px] text-fg-3">{t('vault.codeLeft', { s: left })}</span>}
      {code.data && <CopyButton value={code.data.code} />}
      <ErrorText error={code.error} />
    </div>
  )
}

function Passkeys({ item }: { item: VaultItem }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const remove = useMutation({
    mutationFn: (pid: string) => del(`/api/vault/${item.id}/passkeys/${pid}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: vaultKey(org.id) }),
  })
  const list = useVault().data?.find((i) => i.id === item.id)?.passkeys ?? item.passkeys ?? []
  return (
    <Field group label={t('vault.passkeys')}>
      {list.length === 0 ? (
        <p className="text-[13px] text-fg-3">{t('vault.noPasskeys')}</p>
      ) : (
        <div className="rounded-ui border border-line">
          {list.map((p) => (
            <div key={p.id} className="flex items-center gap-3 border-b border-line px-3 py-2 last:border-b-0">
              <Fingerprint size={15} className="text-fg-2" />
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13.5px]">
                  {p.rp_id}
                  {p.user_name && <span className="text-fg-2"> · {p.user_name}</span>}
                </p>
                <p className="font-mono text-[11px] text-fg-3">
                  {p.last_used_at ? t('time.ago', { t: ago(p.last_used_at) }) : t('time.never')} · {p.credential_id.slice(0, 12)}…
                </p>
              </div>
              {item.can_manage && (
                <button type="button" title={t('common.delete')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(t('vault.deletePasskeyConfirm', { site: p.rp_id })) && remove.mutate(p.id)}>
                  <Trash2 size={14} />
                </button>
              )}
            </div>
          ))}
        </div>
      )}
      <ErrorText error={remove.error} />
    </Field>
  )
}
