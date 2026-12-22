import { Fingerprint, Smartphone } from 'lucide-react'
import { useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { post } from '../api'
import { LogoMark } from '../components/Logo'
import { Button, ErrorText, Field, Input } from '../components/ui'
import { t } from '../i18n'
import { passkeyAssertion, passkeyBlocker, passkeyError } from '../passkey'

/**
 * The iOS app's sign-in page, opened in a browser sheet for servers whose domain the app
 * cannot use passkeys at. It checks a password or a passkey, then hands the app a
 * one-time code through `genesisx://auth`; only the app that opened the sheet can use
 * the code. The browser itself stays signed out.
 */
export default function AppAuth() {
  const [params] = useSearchParams()
  const purpose = params.get('purpose') === 'unlock' ? 'unlock' : 'signin'
  const challenge = params.get('challenge') ?? ''
  const state = params.get('state') ?? ''
  const [email, setEmail] = useState(params.get('email') ?? '')
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const [done, setDone] = useState<string | null>(null)
  const blocker = passkeyBlocker()
  const valid = /^[A-Za-z0-9_-]{43}$/.test(challenge)

  async function finish(body: Record<string, unknown>, passkey = false) {
    setBusy(true)
    setError(null)
    try {
      const { code } = await post<{ code: string }>('/api/auth/app-code', { purpose, challenge, ...body })
      const back = `genesisx://auth?${new URLSearchParams({ code, state })}`
      setDone(back)
      location.href = back
    } catch (e) {
      setError(passkey ? passkeyError(e) : e)
    } finally {
      setBusy(false)
    }
  }

  return (
    <main className="flex min-h-full items-center justify-center p-6">
      <form
        className="flex w-full max-w-[380px] flex-col gap-5"
        onSubmit={(e) => {
          e.preventDefault()
          finish({ email, password })
        }}
      >
        <div className="mb-2 flex flex-col items-center gap-4 text-center">
          <LogoMark size={40} className="text-ink" />
          <div>
            <h1 className="text-[22px] font-semibold tracking-tight">{t(purpose === 'unlock' ? 'appAuth.unlockTitle' : 'appAuth.title')}</h1>
            <p className="mt-1 text-[14px] text-fg-2">{t('appAuth.sub', { host: location.host })}</p>
          </div>
        </div>
        {!valid ? (
          <ErrorText error={new Error(t('appAuth.bad'))} />
        ) : done ? (
          <div className="flex flex-col items-center gap-3 text-center text-[14px] text-fg-2">
            <Smartphone size={22} className="text-fg-3" />
            {t('appAuth.done')}
            <a href={done} className="text-ink underline">
              {t('appAuth.open')}
            </a>
          </div>
        ) : (
          <>
            <Field label={t('login.email')}>
              <Input type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="username" required autoFocus={!email} />
            </Field>
            <Field label={t('login.password')}>
              <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" required autoFocus={!!email} />
            </Field>
            <ErrorText error={error} />
            <Button type="submit" variant="primary" disabled={busy || !email || !password} className="w-full justify-center">
              {t(purpose === 'unlock' ? 'vault.unlock' : 'login.signIn')}
            </Button>
            <div className="flex items-center gap-3 text-[12.5px] text-fg-3">
              <span className="h-px flex-1 bg-line" />
              {t('login.or')}
              <span className="h-px flex-1 bg-line" />
            </div>
            <Button
              type="button"
              icon={<Fingerprint size={15} />}
              disabled={busy || !!blocker}
              className="w-full justify-center"
              onClick={async () => {
                try {
                  const credential = await passkeyAssertion('/api/auth/passkey/login/begin')
                  await finish({ credential }, true)
                } catch (e) {
                  setError(passkeyError(e))
                }
              }}
            >
              {t('login.passkey')}
            </Button>
            {blocker && <p className="text-center text-[12px] text-fg-3">{blocker}</p>}
          </>
        )}
      </form>
    </main>
  )
}
