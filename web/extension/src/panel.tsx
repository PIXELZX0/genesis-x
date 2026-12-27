/** The side panel: the web panel's chat, beside any page. */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ExternalLink, Settings as Gear } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import './style.css'
import { ApiError } from '../../src/api'
import { Announcer } from '../../src/components/a11y'
import { Dialogs } from '../../src/components/dialogs'
import { FieldErrors } from '../../src/components/FieldErrors'
import { LogoMark } from '../../src/components/Logo'
import { cx } from '../../src/components/ui'
import { OrgProvider, useMe, useOrg } from '../../src/ctx'
import { I18nProvider, t } from '../../src/i18n'
import Chat from '../../src/pages/Chat'
import { useRoomEvents } from '../../src/rooms'
import { getRemote, request, setRemote } from '../../src/server'
import { AskCard } from './AskCard'
import { Connect } from './Connect'
import { api, save, type Saved } from './env'
import { useBackground, useSaved } from './hooks'
import { PageBar, useClip } from './PageBar'
import { Settings } from './Settings'

const LAST = 'gx.ext.path'

function App() {
  const saved = useSaved()
  if (!saved) return null
  if (!saved.server || !saved.token) return <Connect last={saved.server} />
  return <SignedIn key={saved.token} saved={saved} />
}

function SignedIn({ saved }: { saved: Saved }) {
  const qc = useMemo(() => {
    const base = saved.server!
    setRemote({ base, token: saved.token!, open: (path) => void api.tabs.create({ url: base + path }), AboveComposer: PageBar })
    return new QueryClient({ defaultOptions: { queries: { staleTime: 5_000 } } })
  }, [saved.server, saved.token])
  return (
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[localStorage.getItem(LAST) ?? '/chat']}>
        <Shell saved={saved} />
        <Dialogs />
        <FieldErrors />
      </MemoryRouter>
    </QueryClientProvider>
  )
}

function Shell({ saved }: { saved: Saved }) {
  const me = useMe()
  const out = me.error instanceof ApiError && me.error.status === 401
  useEffect(() => {
    if (out) void api.storage.local.remove('token')
  }, [out])
  if (me.data?.orgs.length)
    return (
      <OrgProvider me={me.data}>
        <Frame saved={saved} />
      </OrgProvider>
    )
  return <p className="flex h-full items-center justify-center p-6 text-center text-fg-3">{me.data ? t('app.noOrg') : me.error ? t('app.unreachable') : t('app.loading')}</p>
}

function Frame({ saved }: { saved: Saved }) {
  useRoomEvents()
  const { org } = useOrg()
  const { pathname } = useLocation()
  const [settings, setSettings] = useState(false)
  const { asks, connected } = useBackground('panel')
  const waits = useClip()
  useEffect(() => void save({ org: org.id }), [org.id])
  useEffect(() => localStorage.setItem(LAST, pathname), [pathname])
  if (settings) return <Settings saved={saved} onClose={() => setSettings(false)} />
  const on = !!saved.access
  return (
    <div className="flex h-full flex-col">
      <header className="flex h-[46px] shrink-0 items-center gap-2.5 border-b border-line px-3.5">
        <LogoMark size={17} />
        <span className="mr-auto text-[14px] font-semibold">Genesis X</span>
        <button type="button" onClick={() => setSettings(true)} title={on && !connected ? t('ext.offline') : t('ext.access')} className="flex cursor-pointer items-center gap-1.5 rounded-full border border-line-strong px-2.5 py-1 text-[12px] text-fg-2 hover:text-fg">
          <span className={cx('size-[7px] rounded-full', !on ? 'bg-idle' : connected ? 'bg-ok' : 'bg-warn')} />
          {t(on ? 'ext.agentsOn' : 'ext.agentsOff')}
        </button>
        <button type="button" className="hit cursor-pointer text-fg-2 hover:text-fg" aria-label={t('ext.settings')} title={t('ext.settings')} onClick={() => setSettings(true)}>
          <Gear size={16} />
        </button>
        <button type="button" className="hit cursor-pointer text-fg-2 hover:text-fg" aria-label={t('ext.openPanel')} title={t('ext.openPanel')} onClick={() => getRemote()?.open(pathname)}>
          <ExternalLink size={16} />
        </button>
      </header>
      <main className="min-h-0 flex-1 overflow-hidden">
        <Routes>
          <Route path="/chat" element={<Chat />} />
          <Route path="/chat/:sessionId" element={<Chat />} />
          <Route path="/chat/room/:roomId" element={<Chat />} />
          <Route path="*" element={<Elsewhere />} />
        </Routes>
      </main>
      {waits && <p className="border-t border-line px-3.5 py-2.5 text-[12.5px] text-fg-2">{t('ext.pickChat')}</p>}
      {asks.length > 0 && (
        <div className="flex max-h-[60%] shrink-0 flex-col gap-2 overflow-y-auto border-t border-line p-3">
          {asks.map((a) => (
            <AskCard key={a.id} ask={a} />
          ))}
        </div>
      )}
      <Announcer />
    </div>
  )
}

/** Pages only the panel has open there, in a tab. */
function Elsewhere() {
  const { pathname, search } = useLocation()
  const nav = useNavigate()
  useEffect(() => {
    getRemote()?.open(pathname + search)
    nav('/chat', { replace: true })
  }, [])
  return null
}

// Files on the server need the token, which a plain link does not send.
document.addEventListener(
  'click',
  (e) => {
    const a = (e.target as Element | null)?.closest?.('a')
    const path = a?.getAttribute('href')
    if (!a || !path?.startsWith('/api/')) return
    e.preventDefault()
    void request(path)
      .then((r) => (r.ok ? r.blob() : Promise.reject(new Error(r.statusText))))
      .then((b) => {
        const url = URL.createObjectURL(b)
        Object.assign(document.createElement('a'), { href: url, download: a.download }).click()
        setTimeout(() => URL.revokeObjectURL(url), 60_000)
      })
      .catch(() => {})
  },
  true,
)

createRoot(document.getElementById('root')!).render(
  <I18nProvider>
    <App />
  </I18nProvider>,
)
