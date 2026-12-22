import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Fingerprint, Lock } from 'lucide-react'
import { useEffect, useState, type ReactNode } from 'react'
import { api, post } from '../api'
import { t } from '../i18n'
import { passkeyBlocker, passkeyError, unlockVaultWithPasskey, type VaultLockState } from '../passkey'
import { Button, ErrorText, Field, Input } from './ui'

export const vaultLockKey = ['vault-lock']

/** Whether the vault is open for this sign-in; refetched when the server says it locked. */
export function useVaultLock() {
  const qc = useQueryClient()
  const q = useQuery({ queryKey: vaultLockKey, queryFn: () => api<VaultLockState>('/api/vault/lock'), staleTime: 30_000 })
  useEffect(() => {
    const locked = () => qc.setQueryData<VaultLockState>(vaultLockKey, (s) => (s ? { ...s, unlocked: false, expires_at: null } : s))
    window.addEventListener('gx:vault-locked', locked)
    return () => window.removeEventListener('gx:vault-locked', locked)
  }, [qc])
  return q
}

/** Shows `children` once the person has opened the vault with their password or a passkey. */
export function VaultGate({ children }: { children: ReactNode }) {
  const lock = useVaultLock()
  if (!lock.data) return lock.error ? <ErrorText error={lock.error} /> : null
  if (!lock.data.unlocked) return <Unlock state={lock.data} />
  return <>{children}</>
}

/** Closes the vault now; the lock screen shows again. */
export function LockButton() {
  const qc = useQueryClient()
  return (
    <Button
      icon={<Lock size={14} />}
      onClick={async () => {
        const s = await post<VaultLockState>('/api/vault/lock')
        qc.setQueryData(vaultLockKey, (old: VaultLockState | undefined) => ({ ...old, ...s, expires_at: null }))
        qc.removeQueries({ queryKey: ['vault'] })
        qc.removeQueries({ queryKey: ['agent-vault'] })
      }}
    >
      {t('vault.lock')}
    </Button>
  )
}

function Unlock({ state }: { state: VaultLockState }) {
  const qc = useQueryClient()
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const blocker = passkeyBlocker()

  async function opened(s: VaultLockState) {
    qc.setQueryData(vaultLockKey, { ...state, ...s })
    await qc.invalidateQueries({ queryKey: ['vault'] })
    await qc.invalidateQueries({ queryKey: ['agent-vault'] })
  }

  async function run(f: () => Promise<VaultLockState>, passkey = false) {
    setBusy(true)
    setError(null)
    try {
      await opened(await f())
    } catch (e) {
      setError(passkey ? passkeyError(e) : e)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex justify-center py-16">
      <form
        className="flex w-full max-w-[380px] flex-col gap-5"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post<VaultLockState>('/api/vault/unlock', { password }))
        }}
      >
        <div className="flex flex-col items-center gap-3 text-center">
          <span className="flex size-11 items-center justify-center rounded-full border border-line bg-surface text-fg-2">
            <Lock size={18} />
          </span>
          <div>
            <h2 className="text-[18px] font-semibold tracking-tight">{t('vault.locked')}</h2>
            <p className="mt-1 text-[13.5px] text-fg-2">{t('vault.lockedBody', { n: state.minutes })}</p>
          </div>
        </div>
        <Field label={t('login.password')}>
          <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" autoFocus required />
        </Field>
        <ErrorText error={error} />
        <Button type="submit" variant="primary" disabled={busy || !password} className="w-full justify-center">
          {t('vault.unlock')}
        </Button>
        {state.passkeys && (
          <>
            <div className="flex items-center gap-3 text-[12.5px] text-fg-3">
              <span className="h-px flex-1 bg-line" />
              {t('login.or')}
              <span className="h-px flex-1 bg-line" />
            </div>
            <Button type="button" icon={<Fingerprint size={15} />} disabled={busy || !!blocker} className="w-full justify-center" onClick={() => run(unlockVaultWithPasskey, true)}>
              {t('vault.unlockPasskey')}
            </Button>
            {blocker && <p className="text-center text-[12px] text-fg-3">{blocker}</p>}
          </>
        )}
      </form>
    </div>
  )
}
