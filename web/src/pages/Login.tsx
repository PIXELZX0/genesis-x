import { useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRound, Lock, MailCheck } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { api, post, type NamedRole } from '../api'
import { Button, ErrorText, Field, Input } from '../components/ui'
import { t } from '../i18n'
import { roleNames } from '../roles'
import { LogoMark } from '../components/Logo'
import { canAutofillPasskeys, passkeyBlocker, passkeyError, signInWithPasskey } from '../passkey'

type Mode = 'login' | 'register' | 'forgot' | 'reset' | 'invite'

interface Invitation {
  email: string
  org: string
  role: string
  roles: NamedRole[]
  invited_by: string | null
  has_account: boolean
}

export default function Login() {
  const [params, setParams] = useSearchParams()
  const resetToken = params.get('reset')
  const inviteToken = params.get('invite')
  const [mode, setModeState] = useState<Mode>(resetToken ? 'reset' : inviteToken ? 'invite' : 'login')
  const [form, setForm] = useState({ email: '', name: '', password: '' })
  const [sentTo, setSentTo] = useState<string | null>(null)
  const options = useQuery({ queryKey: ['auth-options'], queryFn: () => api<{ signup: boolean; password_reset: boolean }>('/api/auth/options') })
  const invite = useQuery({
    queryKey: ['invite', inviteToken],
    queryFn: () => api<Invitation>(`/api/auth/invite?token=${encodeURIComponent(inviteToken ?? '')}`),
    enabled: mode === 'invite' && !!inviteToken,
    retry: false,
  })
  const [error, setError] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  // Bumped to start a new autofill request after the last one ended.
  const [autofillRun, setAutofillRun] = useState(0)
  const autofill = useRef<{ abort: AbortController; done: Promise<unknown> } | null>(null)
  const nav = useNavigate()
  const qc = useQueryClient()
  const passkeys = passkeyBlocker() === null

  // An invitation to someone with an account: they sign in, and join with the link.
  const accepting = mode === 'invite' && !!invite.data?.has_account

  async function signedIn() {
    if (accepting) await post('/api/auth/invite/accept', { token: inviteToken })
    await qc.invalidateQueries({ queryKey: ['me'] })
    nav('/')
  }

  function setMode(m: Mode) {
    setModeState(m)
    setError(null)
    setSentTo(null)
    // Leave a reset or invitation link once the person moves on from it.
    if (m !== 'reset' && m !== 'invite' && (resetToken || inviteToken)) setParams({}, { replace: true })
  }

  // Offer the browser's passkeys for this site in the email field's autofill.
  useEffect(() => {
    if (mode !== 'login') return
    const abort = new AbortController()
    let live = true
    const done = canAutofillPasskeys().then(async (ok) => {
      if (!ok || !live) return
      try {
        await signInWithPasskey({ conditional: true, signal: abort.signal })
        await signedIn()
      } catch (e) {
        // A browser that only claims to offer passkeys in the field: nobody pressed anything, so nothing is said.
        if (!live || (e as Error).name === 'NotSupportedError') return
        // Not restarted on failure, so a server that refuses does not loop; the button retries.
        setError(passkeyError(e))
      }
    })
    autofill.current = { abort, done }
    return () => {
      live = false
      abort.abort()
    }
  }, [mode, autofillRun])

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      if (mode === 'forgot') {
        await post('/api/auth/password/forgot', { email: form.email })
        setSentTo(form.email)
        return
      }
      if (mode === 'reset') await post('/api/auth/password/reset', { token: resetToken, password: form.password })
      else if (accepting) await post('/api/auth/login', { email: invite.data?.email, password: form.password })
      else if (mode === 'invite') await post('/api/auth/register', { ...form, email: invite.data?.email ?? '', invite: inviteToken })
      else await post(mode === 'login' ? '/api/auth/login' : '/api/auth/register', form)
      await signedIn()
    } catch (err) {
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  async function passkey() {
    setBusy(true)
    setError(null)
    // A browser runs one WebAuthn request at a time: end the autofill one first.
    const pending = autofill.current
    pending?.abort.abort()
    await pending?.done
    try {
      await signInWithPasskey()
      await signedIn()
    } catch (err) {
      setError(passkeyError(err))
      setAutofillRun((n) => n + 1)
    } finally {
      setBusy(false)
    }
  }

  const titles: Record<Mode, [string, string]> = {
    login: [t('login.title'), t('login.tagline')],
    register: [t('login.registerTitle'), t('login.tagline')],
    forgot: [t('login.forgotTitle'), t('login.forgotSub')],
    reset: [t('login.resetTitle'), t('login.resetSub')],
    invite: [
      invite.data ? t('login.inviteTitle', { org: invite.data.org }) : t('login.registerTitle'),
      invite.data ? t(accepting ? (invite.data.invited_by ? 'login.inviteSubAccount' : 'login.inviteSubAccountAnon') : invite.data.invited_by ? 'login.inviteSub' : 'login.inviteSubAnon', { name: invite.data.invited_by ?? '', role: roleNames(invite.data.roles) }) : t('login.tagline'),
    ],
  }
  const [title, sub] = titles[mode]
  const submitLabel: Record<Mode, string> = {
    login: t('login.signIn'),
    register: t('login.createAccount'),
    forgot: t('login.sendLink'),
    reset: t('login.setPassword'),
    invite: accepting ? t('login.signInJoin') : t('login.join'),
  }
  const canSignUp = options.data?.signup !== false

  return (
    <main className="flex min-h-full items-center justify-center p-6">
      <form onSubmit={submit} className="flex w-full max-w-[380px] flex-col gap-5">
        <div className="mb-2 flex flex-col items-center gap-4 text-center">
          <LogoMark size={40} className="text-ink" />
          <div>
            <h1 className="text-[22px] font-semibold tracking-tight">{title}</h1>
            <p className="mt-1 text-[14px] text-fg-2">{sub}</p>
          </div>
        </div>
        {(mode === 'register' || (mode === 'invite' && !accepting)) && (
          <Field label={t('common.name')}>
            <Input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} autoComplete="name" required autoFocus={mode === 'invite'} />
          </Field>
        )}
        {mode === 'invite' && invite.data && (
          <Field label={t('login.email')} hint={t('login.inviteEmailHint')}>
            <div className="relative">
              <Input type="email" value={invite.data.email} readOnly className="bg-surface pr-9 text-fg-3" autoComplete="email" />
              <Lock size={13} className="absolute top-1/2 right-3 -translate-y-1/2 text-fg-3" />
            </div>
          </Field>
        )}
        {(mode === 'login' || mode === 'register' || mode === 'forgot') && (
          <Field label={t('login.email')}>
            <Input type="email" value={form.email} onChange={(e) => setForm({ ...form, email: e.target.value })} autoComplete={mode === 'login' && passkeys ? 'username webauthn' : 'email'} required autoFocus />
          </Field>
        )}
        {mode !== 'forgot' && (
          <div className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between">
              <label htmlFor="password" className="text-[13px] text-fg-2">{mode === 'reset' ? t('login.newPassword') : t('login.password')}</label>
              {mode === 'login' && options.data?.password_reset && (
                <button type="button" className="cursor-pointer text-[12.5px] text-fg-2 hover:text-fg" onClick={() => setMode('forgot')}>
                  {t('login.forgot')}
                </button>
              )}
            </div>
            <Input id="password" type="password" value={form.password} onChange={(e) => setForm({ ...form, password: e.target.value })} autoComplete={mode === 'login' || accepting ? 'current-password' : 'new-password'} required autoFocus={mode === 'reset' || accepting} />
            {mode !== 'login' && !accepting && <span className="text-[12px] text-fg-3">{t('login.passwordHint')}</span>}
          </div>
        )}
        <ErrorText error={error ?? (mode === 'invite' ? invite.error : null)} />
        <Button variant="primary" type="submit" disabled={busy || (mode === 'invite' && !invite.data)}>
          {submitLabel[mode]}
        </Button>
        {sentTo && (
          <div className="flex gap-2.5 rounded-ui border border-line bg-surface p-3 text-[12.5px] leading-relaxed text-fg-2">
            <MailCheck size={15} className="mt-0.5 shrink-0 text-ok" />
            {t('login.sent', { email: sentTo })}
          </div>
        )}
        {(mode === 'login' || accepting) && passkeys && (
          <>
            <div className="flex items-center gap-3 text-[12px] text-fg-3">
              <span className="h-px flex-1 bg-line" />
              {t('login.or')}
              <span className="h-px flex-1 bg-line" />
            </div>
            <Button type="button" icon={<KeyRound size={15} />} disabled={busy} onClick={passkey}>
              {t('login.passkey')}
            </Button>
          </>
        )}
        {mode === 'login' ? (
          canSignUp ? (
            <p className="text-center text-[13px] text-fg-2">
              {t('login.newHere')}
              <button type="button" className="cursor-pointer text-fg underline-offset-4 hover:underline" onClick={() => setMode('register')}>
                {t('login.createAnAccount')}
              </button>
            </p>
          ) : (
            options.data && <p className="text-center text-[13px] text-fg-2">{t('login.inviteOnly')}</p>
          )
        ) : accepting ? null : (
          <p className="text-center text-[13px] text-fg-2">
            {mode === 'forgot' || mode === 'reset' ? t('login.remembered') : t('login.haveAccount')}
            <button type="button" className="cursor-pointer text-fg underline-offset-4 hover:underline" onClick={() => setMode('login')}>
              {t('login.signIn')}
            </button>
          </p>
        )}
      </form>
    </main>
  )
}
