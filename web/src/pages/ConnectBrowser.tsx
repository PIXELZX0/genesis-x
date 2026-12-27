import { useMutation } from '@tanstack/react-query'
import { CircleCheck, Puzzle } from 'lucide-react'
import { Navigate, useLocation, useSearchParams } from 'react-router-dom'
import { ApiError, post } from '../api'
import { usePageTitle } from '../components/a11y'
import { Button, ErrorText } from '../components/ui'
import { useMe } from '../ctx'
import { t } from '../i18n'

/**
 * Where the browser extension signs in: the person confirms, and the page puts a one-time code
 * in its own address, which the extension reads from the tab. Only the extension that opened the
 * page can use the code.
 */
export default function ConnectBrowser() {
  const [params] = useSearchParams()
  const at = useLocation()
  const me = useMe()
  const challenge = params.get('challenge') ?? ''
  const state = params.get('state') ?? ''
  usePageTitle(t('connect.title'))
  const connect = useMutation({
    mutationFn: () => post<{ code: string }>('/api/auth/extension-code', { challenge }),
    onSuccess: ({ code }) => history.replaceState(null, '', `${location.pathname}#${new URLSearchParams({ code, state })}`),
  })
  if (me.error instanceof ApiError && me.error.status === 401) return <Navigate to={`/login?next=${encodeURIComponent(at.pathname + at.search)}`} replace />
  if (!me.data) return null
  const valid = /^[A-Za-z0-9_-]{43}$/.test(challenge)
  return (
    <main className="flex min-h-full items-center justify-center p-6">
      <div className="flex w-full max-w-[380px] flex-col items-center gap-5 text-center">
        {connect.isSuccess ? <CircleCheck size={32} className="text-ok" aria-hidden /> : <Puzzle size={32} aria-hidden />}
        <h1 className="text-[22px] font-semibold tracking-tight">{t(connect.isSuccess ? 'connect.done' : 'connect.title')}</h1>
        {connect.isSuccess ? (
          <p className="text-[14px] text-fg-2">{t('connect.doneSub')}</p>
        ) : !valid ? (
          <ErrorText error={new Error(t('connect.bad'))} />
        ) : (
          <>
            <p className="text-[14px] leading-relaxed text-fg-2">{t('connect.sub', { email: me.data.email, host: location.host })}</p>
            <p className="rounded-ui border border-line p-3.5 text-left text-[13px] leading-relaxed text-fg-2">{t('connect.what')}</p>
            <ErrorText error={connect.error} />
            <Button variant="primary" className="w-full justify-center" disabled={connect.isPending} onClick={() => connect.mutate()}>
              {t('connect.go')}
            </Button>
          </>
        )}
      </div>
    </main>
  )
}
