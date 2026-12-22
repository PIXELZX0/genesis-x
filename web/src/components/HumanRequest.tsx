import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Maximize2, ShieldCheck } from 'lucide-react'
import { useRef, useState } from 'react'
import { post, type Approval } from '../api'
import { useOrg } from '../ctx'
import { until } from '../format'
import { t } from '../i18n'
import { useVault } from '../pages/Vault'
import { QuestionForm, questionOutcome } from './Question'
import { Button, ErrorText, Field, Input, Segmented, Select } from './ui'
import { VaultGate } from './VaultGate'
import { VncView } from './VncView'

/** Whether an approval is a request for a person to act (a secret, the screen, an answer) rather than decide. */
export const isHumanRequest = (a?: Approval) => a?.kind === 'secret' || a?.kind === 'takeover' || a?.kind === 'question'

function useAnswered(a: Approval) {
  const qc = useQueryClient()
  return () => {
    qc.invalidateQueries({ queryKey: ['approvals'] })
    qc.invalidateQueries({ queryKey: ['session', a.session.id] })
  }
}

/** The line a request shows once answered. */
export function requestOutcome(a: Approval): string {
  if (a.kind === 'question') return questionOutcome(a)
  const by = a.decided_by ?? '—'
  if (a.status === 'expired') return t('human.expired')
  if (a.status === 'denied') return t('human.declined', { by })
  if (a.kind === 'secret') return t('human.secret.given', { by, name: a.result?.name ?? '—' })
  return t('human.takeover.finished', { by })
}

/** What a waiting request asks of the person, answered right where it shows. */
export function HumanRequest({ a }: { a: Approval }) {
  const reason = typeof a.input.reason === 'string' ? a.input.reason : ''
  return (
    <div className="flex flex-col gap-3 px-3 py-3">
      {reason && <p className="text-[14px] leading-relaxed text-fg">{reason}</p>}
      {!a.can_decide ? (
        <span className="text-[12.5px] text-fg-3">{t('approval.waitManager')}</span>
      ) : a.kind === 'question' ? (
        <QuestionForm a={a} />
      ) : a.kind === 'secret' ? (
        <SecretForm a={a} />
      ) : (
        <Takeover a={a} />
      )}
    </div>
  )
}

function Decline({ a, note }: { a: Approval; note?: string }) {
  const answered = useAnswered(a)
  const m = useMutation({ mutationFn: () => post(`/api/approvals/${a.id}`, { approve: false, note }), onSettled: answered })
  return (
    <>
      <ErrorText error={m.error} />
      <Button size="sm" disabled={m.isPending} onClick={() => m.mutate()}>
        {t('human.decline')}
      </Button>
    </>
  )
}

function SecretForm({ a }: { a: Approval }) {
  const { org, isAdmin } = useOrg()
  const answered = useAnswered(a)
  const s = (k: string) => (typeof a.input[k] === 'string' ? (a.input[k] as string) : '')
  const kind = s('kind') === 'api_key' ? 'api_key' : 'login'
  const [source, setSource] = useState<'new' | 'vault'>('new')
  const [name, setName] = useState(s('name'))
  const [username, setUsername] = useState(s('username'))
  const [secret, setSecret] = useState('')
  const [totp, setTotp] = useState('')
  const [sites, setSites] = useState((Array.isArray(a.input.sites) ? (a.input.sites as string[]) : []).join(', '))
  const [env, setEnv] = useState(s('env_name'))
  // Where the agent's team keeps things, when it has one; otherwise the person's own.
  const teamOk = !!a.agent.team_id && org.teams.some((tm) => tm.id === a.agent.team_id)
  const [scope, setScope] = useState<'personal' | 'team' | 'org'>('personal')
  const [itemId, setItemId] = useState('')
  const give = useMutation({
    mutationFn: () =>
      post(
        `/api/approvals/${a.id}/secret`,
        source === 'vault'
          ? { item_id: itemId }
          : {
              name,
              username: kind === 'login' ? username : undefined,
              secret,
              totp: kind === 'login' ? totp : undefined,
              sites: kind === 'login' ? sites.split(/[\n,]/).map((x) => x.trim()).filter(Boolean) : undefined,
              env_name: kind === 'api_key' ? env : undefined,
              scope,
              team_id: scope === 'team' ? a.agent.team_id : null,
            },
      ),
    onSuccess: answered,
  })
  const ready = source === 'vault' ? !!itemId : !!name.trim() && (!!secret || (kind === 'login' && !!totp.trim()))
  const scopes = [
    { id: 'personal' as const, label: t('vault.scope.personal') },
    ...(teamOk ? [{ id: 'team' as const, label: t('vault.scope.team') }] : []),
    ...(isAdmin ? [{ id: 'org' as const, label: t('vault.scope.org') }] : []),
  ]

  return (
    <form
      className="flex flex-col gap-3"
      autoComplete="off"
      onSubmit={(e) => {
        e.preventDefault()
        if (ready) give.mutate()
      }}
    >
      <Segmented value={source} onChange={setSource} className="self-start" options={[{ id: 'new', label: t('human.secret.new') }, { id: 'vault', label: t('human.secret.fromVault') }]} />
      {source === 'vault' ? (
        <VaultGate>
          <VaultPick kind={kind} value={itemId} onChange={setItemId} />
        </VaultGate>
      ) : (
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <Field label={t('human.secret.name')}>
            <Input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          {kind === 'login' ? (
            <Field label={t('human.secret.username')}>
              <Input value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
            </Field>
          ) : (
            <Field label={t('human.secret.env')}>
              <Input mono value={env} placeholder="OPENAI_API_KEY" onChange={(e) => setEnv(e.target.value.toUpperCase())} />
            </Field>
          )}
          <Field label={kind === 'login' ? t('human.secret.password') : t('human.secret.key')} className="sm:col-span-2">
            <Input type="password" mono value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="new-password" data-testid="secret-value" />
          </Field>
          {kind === 'login' && (
            <>
              <Field label={t('human.secret.sites')} hint={t('human.secret.sitesHint')}>
                <Input mono value={sites} placeholder="github.com" onChange={(e) => setSites(e.target.value)} />
              </Field>
              <Field label={t('human.secret.totp')}>
                <Input mono value={totp} placeholder="otpauth://…" onChange={(e) => setTotp(e.target.value)} />
              </Field>
            </>
          )}
          {scopes.length > 1 && (
            <div className="flex flex-wrap items-center gap-3 sm:col-span-2">
              <span className="text-[13px] text-fg-2">{t('human.secret.saveTo')}</span>
              <Segmented value={scope} onChange={setScope} options={scopes} />
            </div>
          )}
        </div>
      )}
      <div className="flex flex-wrap items-center justify-end gap-2 border-t border-line pt-3">
        <ShieldCheck size={14} aria-hidden className="shrink-0 text-fg-3" />
        <span className="min-w-[12rem] flex-1 text-[12px] text-fg-3">
          {t('human.secret.never')} · {t('human.until', { when: until(a.expires_at) })}
        </span>
        <ErrorText error={give.error} />
        <Decline a={a} />
        <Button size="sm" variant="primary" type="submit" disabled={!ready || give.isPending} data-testid="give-secret">
          {source === 'vault' ? t('human.secret.giveExisting') : t('human.secret.give')}
        </Button>
      </div>
    </form>
  )
}

function VaultPick({ kind, value, onChange }: { kind: 'login' | 'api_key'; value: string; onChange: (id: string) => void }) {
  const vault = useVault()
  const items = (vault.data ?? []).filter((i) => i.can_manage && i.kind === kind)
  if (vault.error) return <ErrorText error={vault.error} />
  if (vault.data && !items.length) return <span className="text-[12.5px] text-fg-3">{t('human.secret.noItems')}</span>
  return (
    <Field label={t('human.secret.pick')}>
      <Select value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">—</option>
        {items.map((i) => (
          <option key={i.id} value={i.id}>
            {[i.name, i.username, i.sites?.join(', ')].filter(Boolean).join(' · ')}
          </option>
        ))}
      </Select>
    </Field>
  )
}

function Takeover({ a }: { a: Approval }) {
  const answered = useAnswered(a)
  const screen = useRef<HTMLDivElement>(null)
  const [note, setNote] = useState('')
  const done = useMutation({ mutationFn: () => post(`/api/approvals/${a.id}`, { approve: true, note }), onSuccess: answered })
  return (
    <div className="flex flex-col gap-3">
      <div ref={screen} className="group relative aspect-[16/10] overflow-hidden rounded-ui border border-warn/50 bg-[#050505]">
        {a.vm ? <VncView vmId={a.vm.id} path={`/api/approvals/${a.id}/vnc`} label={a.vm.name ?? undefined} /> : null}
        <button
          type="button"
          onClick={() => screen.current?.requestFullscreen?.()}
          title={t('human.takeover.fullscreen')}
          aria-label={t('human.takeover.fullscreen')}
          className="absolute top-2 right-2 flex size-7 cursor-pointer items-center justify-center rounded-ui bg-black/60 text-fg-2 opacity-0 transition-opacity group-hover:opacity-100 hover:text-fg focus-visible:opacity-100 pointer-coarse:size-11 pointer-coarse:opacity-100"
        >
          <Maximize2 size={14} />
        </button>
      </div>
      <span className="text-[12px] text-fg-3">{t('human.takeover.hint')}</span>
      <div className="flex flex-wrap items-center justify-end gap-2 border-t border-line pt-3">
        <input
          value={note}
          onChange={(e) => setNote(e.target.value)}
          placeholder={t('human.takeover.note')}
          aria-label={t('human.takeover.note')}
          className="h-7 min-w-[12rem] flex-1 rounded-ui border border-field bg-transparent px-2.5 text-[13px] pointer-coarse:h-10 placeholder:text-fg-3 focus:border-fg-2"
        />
        <span className="shrink-0 font-mono text-[11.5px] text-fg-3">{t('human.until', { when: until(a.expires_at) })}</span>
        <ErrorText error={done.error} />
        <Decline a={a} note={note} />
        <Button size="sm" variant="primary" disabled={done.isPending} onClick={() => done.mutate()} data-testid="takeover-done">
          {t('human.takeover.done')}
        </Button>
      </div>
    </div>
  )
}
