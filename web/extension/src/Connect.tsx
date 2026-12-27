import { useEffect, useState } from 'react'
import { LogoMark } from '../../src/components/Logo'
import { Button, ErrorText, Field, Input } from '../../src/components/ui'
import { t } from '../../src/i18n'
import { api, b64 } from './env'

/** `gx.example.com` → `https://gx.example.com`; this computer and addresses without a name are http. */
function origin(typed: string): string | null {
  const s = typed.trim()
  const full = /^https?:\/\//i.test(s) ? s : `${/^(localhost|[\d.]+|\[)(:|\/|$|.*\])/i.test(s) ? 'http' : 'https'}://${s}`
  return s && URL.canParse(full) ? new URL(full).origin : null
}

export function Connect({ last }: { last?: string }) {
  const [server, setServer] = useState(last ?? '')
  const [error, setError] = useState<Error | null>(null)
  useEffect(() => {
    const on = (c: Record<string, chrome.storage.StorageChange>, area: string) => {
      if (area === 'session' && c.signInError?.newValue) setError(new Error(t('ext.failed', { error: String(c.signInError.newValue) })))
    }
    api.storage.onChanged.addListener(on)
    return () => api.storage.onChanged.removeListener(on)
  }, [])

  async function open(at: string, access: Promise<boolean>) {
    if (!(await access)) return setError(new Error(t('ext.noAccess')))
    const verifier = b64(crypto.getRandomValues(new Uint8Array(32)))
    const challenge = b64(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier)))
    const state = b64(crypto.getRandomValues(new Uint8Array(16)))
    const tab = await api.tabs.create({ url: 'about:blank' })
    await api.storage.session.remove('signInError')
    await api.storage.session.set({ signIn: { tab: tab.id, server: at, verifier, state } })
    await api.tabs.update(tab.id!, { url: `${at}/connect-browser?${new URLSearchParams({ challenge, state })}` })
  }

  return (
    <form
      className="flex h-full flex-col justify-center gap-5 px-7"
      onSubmit={(e) => {
        e.preventDefault()
        setError(null)
        const at = origin(server)
        if (!at) return setError(new Error(t('ext.badServer')))
        const u = new URL(at)
        // Right away: browsers ask only in direct answer to a click.
        const access = api.permissions.request({ origins: [`${u.protocol}//${u.hostname}/*`] })
        open(at, access).catch(setError)
      }}
    >
      <LogoMark size={32} />
      <div className="flex flex-col gap-2">
        <h1 className="text-[20px] font-semibold tracking-tight">{t('ext.title')}</h1>
        <p className="text-[13px] leading-relaxed text-fg-2">{t('ext.intro')}</p>
      </div>
      <Field label={t('ext.server')} hint={t('ext.serverHint')}>
        <Input mono value={server} onChange={(e) => setServer(e.target.value)} placeholder="https://gx.example.com" spellCheck={false} autoCapitalize="off" autoFocus />
      </Field>
      <ErrorText error={error} />
      <Button type="submit" variant="primary" className="w-full justify-center" disabled={!server.trim()}>
        {t('connect.go')}
      </Button>
      <p className="text-[12px] leading-relaxed text-fg-3">{t('ext.connectHint')}</p>
    </form>
  )
}
