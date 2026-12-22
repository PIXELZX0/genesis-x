import type { MailTest, SmtpSecurity, SmtpSettings } from '../api'
import { t } from '../i18n'
import { Field, Input, Segmented } from './ui'

/** The SMTP part of a mail server form; port stays text while typing. */
export interface SmtpForm {
  host: string
  port: string
  security: SmtpSecurity
  username: string
  password: string
  from_address: string
  from_name: string
}

const DEFAULT_PORT: Record<SmtpSecurity, string> = { starttls: '587', tls: '465', none: '25' }

export function smtpForm(s?: SmtpSettings | null): SmtpForm {
  return {
    host: s?.host ?? '',
    port: s ? String(s.port) : DEFAULT_PORT.starttls,
    security: s?.security ?? 'starttls',
    username: s?.username ?? '',
    password: '',
    from_address: s?.from_address ?? '',
    from_name: s?.from_name ?? '',
  }
}

/** The request body. An empty password keeps the saved one, unless the username is
 * cleared too, which also clears the password. */
export function smtpBody(f: SmtpForm) {
  return {
    host: f.host.trim(),
    port: Number(f.port) || null,
    security: f.security,
    username: f.username.trim(),
    password: f.password ? f.password : f.username.trim() ? undefined : '',
    from_address: f.from_address.trim(),
    from_name: f.from_name.trim(),
  }
}

export const smtpReady = (f: SmtpForm) => !!f.host.trim() && !!f.from_address.trim()

export function SmtpFields({ f, set, hasPassword, disabled }: { f: SmtpForm; set: (f: SmtpForm) => void; hasPassword?: boolean; disabled?: boolean }) {
  const setSecurity = (security: SmtpSecurity) => {
    // Follow the usual port of the new mode unless a custom port was typed.
    const port = !f.port || f.port === DEFAULT_PORT[f.security] ? DEFAULT_PORT[security] : f.port
    set({ ...f, security, port })
  }
  return (
    <fieldset disabled={disabled} className="contents">
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[minmax(0,1fr)_120px]">
        <Field label={t('smtp.host')}>
          <Input mono value={f.host} onChange={(e) => set({ ...f, host: e.target.value })} placeholder="smtp.example.com" />
        </Field>
        <Field label={t('smtp.port')}>
          <Input mono inputMode="numeric" value={f.port} onChange={(e) => set({ ...f, port: e.target.value.replace(/\D/g, '') })} />
        </Field>
      </div>
      <Field group label={t('smtp.security')} hint={t('smtp.securityHint')}>
        <Segmented
          className="self-start"
          value={f.security}
          onChange={setSecurity}
          options={[
            { id: 'starttls', label: 'STARTTLS' },
            { id: 'tls', label: 'TLS' },
            { id: 'none', label: t('smtp.none') },
          ]}
        />
      </Field>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('smtp.username')}>
          <Input value={f.username} onChange={(e) => set({ ...f, username: e.target.value })} placeholder={t('smtp.optional')} autoComplete="off" />
        </Field>
        <Field label={t('smtp.password')}>
          <Input type="password" value={f.password} onChange={(e) => set({ ...f, password: e.target.value })} placeholder={hasPassword ? t('smtp.passwordKeep') : t('smtp.optional')} autoComplete="new-password" />
        </Field>
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('smtp.fromAddress')}>
          <Input type="email" value={f.from_address} onChange={(e) => set({ ...f, from_address: e.target.value })} placeholder="bot@example.com" />
        </Field>
        <Field label={t('smtp.fromName')}>
          <Input value={f.from_name} onChange={(e) => set({ ...f, from_name: e.target.value })} placeholder={t('smtp.optional')} />
        </Field>
      </div>
    </fieldset>
  )
}

/** How a test email went, in one line. */
export function testText(r: MailTest) {
  return r.ok ? t('smtp.testOk', { to: r.to ?? '', ms: r.latency_ms ?? 0 }) : t('smtp.testFailed', { error: r.error ?? '' })
}

export const securityLabel = (s: SmtpSecurity) => (s === 'none' ? t('smtp.none') : s.toUpperCase())
