import { useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { post } from '../api'
import { Button, ErrorText, Field, Input } from '../components/ui'
import { t } from '../i18n'
import { LogoMark } from '../components/Logo'

export default function Login() {
  const [mode, setMode] = useState<'login' | 'register'>('login')
  const [form, setForm] = useState({ email: '', name: '', password: '' })
  const [error, setError] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  const nav = useNavigate()
  const qc = useQueryClient()

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await post(mode === 'login' ? '/api/auth/login' : '/api/auth/register', form)
      await qc.invalidateQueries({ queryKey: ['me'] })
      nav('/')
    } catch (err) {
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex h-full items-center justify-center p-6">
      <form onSubmit={submit} className="flex w-[380px] flex-col gap-5">
        <div className="mb-2 flex flex-col items-center gap-4 text-center">
          <LogoMark size={40} className="text-ink" />
          <div>
            <h1 className="text-[22px] font-semibold tracking-tight">{mode === 'login' ? t('login.title') : t('login.registerTitle')}</h1>
            <p className="mt-1 text-[14px] text-fg-2">{t('login.tagline')}</p>
          </div>
        </div>
        {mode === 'register' && (
          <Field label={t('common.name')}>
            <Input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} autoComplete="name" required />
          </Field>
        )}
        <Field label={t('login.email')}>
          <Input type="email" value={form.email} onChange={(e) => setForm({ ...form, email: e.target.value })} autoComplete="email" required autoFocus />
        </Field>
        <Field label={t('login.password')} hint={mode === 'register' ? t('login.passwordHint') : undefined}>
          <Input type="password" value={form.password} onChange={(e) => setForm({ ...form, password: e.target.value })} autoComplete={mode === 'login' ? 'current-password' : 'new-password'} required />
        </Field>
        <ErrorText error={error} />
        <Button variant="primary" type="submit" disabled={busy}>
          {mode === 'login' ? t('login.signIn') : t('login.createAccount')}
        </Button>
        <p className="text-center text-[13px] text-fg-2">
          {mode === 'login' ? t('login.newHere') : t('login.haveAccount')}
          <button type="button" className="cursor-pointer text-fg underline-offset-4 hover:underline" onClick={() => (setMode(mode === 'login' ? 'register' : 'login'), setError(null))}>
            {mode === 'login' ? t('login.createAnAccount') : t('login.signIn')}
          </button>
        </p>
      </form>
    </div>
  )
}
