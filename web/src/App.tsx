import { useEffect } from 'react'
import { Navigate, Outlet, Route, Routes, useLocation, useParams } from 'react-router-dom'
import { ApiError } from './api'
import { apart } from './apart'
import { Announcer } from './components/a11y'
import { Dialogs } from './components/dialogs'
import { FieldErrors } from './components/FieldErrors'
import { MarkdownFile } from './components/LazyMarkdown'
import { Sidebar } from './components/Sidebar'
import { TabBar } from './components/TabBar'
import { OrgProvider, useMe } from './ctx'
import { t } from './i18n'
import { isPreview, LastStyles, LookLayout, LookOff, LookPage, LookStyles } from './look/look'
import { loadPages, page } from './page'
import { useRoomEvents } from './rooms'

const Overview = page('/', () => import('./pages/Overview'))
const Chat = page('/chat/*', () => (MarkdownFile.load(), import('./pages/Chat')))
const Agents = page('/agents', () => import('./pages/Agents'))
const AgentDetail = page('/agents/:id', () => import('./pages/AgentDetail'))
const Vms = page('/computers', () => import('./pages/Vms'))
const VmDetail = page('/computers/:id', () => import('./pages/VmDetail'))
const Automation = page('/automation', () => import('./pages/Automation'))
const Approvals = page('/approvals', () => import('./pages/Approvals'))
const Skills = page('/skills', () => import('./pages/Skills'))
const SkillPage = page('/skills/:id', () => import('./pages/Skills').then((m) => ({ default: m.SkillPage })))
const Artifacts = page('/artifacts', () => import('./pages/Artifacts'))
const ArtifactPage = page('/artifacts/:id', () => import('./pages/Artifacts').then((m) => ({ default: m.ArtifactPage })))
const Widgets = page('/widgets', () => import('./pages/Widgets'))
const Accounts = page('/accounts', () => import('./pages/Accounts'))
const Plugins = page('/plugins', () => import('./pages/Plugins'))
const Providers = page('/providers', () => import('./pages/Providers'))
const Members = page('/members', () => import('./pages/Members'))
const Vault = page('/vault', () => import('./pages/Vault'))
const Storage = page('/storage', () => import('./pages/Storage'))
const Email = page('/email', () => import('./pages/Email'))
const ApiKeys = page('/keys', () => import('./pages/ApiKeys'))
const Nodes = page('/nodes', () => import('./pages/Nodes'))
const AuditLog = page('/audit', () => import('./pages/AuditLog'))
const More = page('/more', () => import('./pages/More'))
const SystemEmail = page('/settings/email', () => import('./pages/SystemEmail'))
const SystemFiles = page('/settings/files', () => import('./pages/SystemFiles'))
const SystemSignup = page('/settings/signup', () => import('./pages/SystemSignup'))
const Updates = page('/settings/updates', () => import('./pages/Updates'))
const Themes = page('/themes', () => import('./pages/Themes'))
const ThemeEditor = page('/themes/:id', () => import('./pages/ThemeEditor'))
const PluginPage = page('/p/:plugin/:name/*', () => import('./pages/PluginPage'))
const Login = page('/login', () => import('./pages/Login'))
const AppAuth = page('/app-auth', () => import('./pages/AppAuth'))
const ConnectBrowser = page('/connect-browser', () => import('./pages/ConnectBrowser'))
/** With the canvas library, which no other page needs: loaded only when it is opened. */
const RuleEditor = apart(() => import('./pages/RuleEditor').then((m) => m.default))

function Shell() {
  const me = useMe()
  if (me.isLoading)
    return (
      <div className="flex h-full items-center justify-center text-fg-3">
        <LastStyles />
        {t('app.loading')}
      </div>
    )
  if (me.error instanceof ApiError && me.error.status === 401) return <Navigate to="/login" replace />
  if (!me.data) return <div className="flex h-full items-center justify-center text-err">{t('app.unreachable')}</div>
  if (me.data.orgs.length === 0) return <div className="flex h-full items-center justify-center text-fg-2">{t('app.noOrg')}</div>
  return (
    <OrgProvider me={me.data}>
      <Frame />
    </OrgProvider>
  )
}

/** The page between its navigation: a sidebar beside it, or on a phone a tab bar under it. */
function Frame() {
  useRoomEvents()
  // The first part of the address, for CSS: `[data-page='/agents']`.
  const at = `/${useLocation().pathname.split('/')[1]}`
  useEffect(() => (isPreview ? undefined : loadPages()), [])
  return (
    <div className="app-shell flex h-full flex-col pt-[env(safe-area-inset-top)] md:flex-row">
      <a href="#main" className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-ui focus:bg-ink focus:px-4 focus:py-2 focus:text-[14px] focus:font-medium focus:text-on-ink">
        {t('nav.skip')}
      </a>
      <LookStyles />
      <LookLayout
        sidebar={<Sidebar />}
        page={
          <main id="main" data-page={at} tabIndex={-1} className="min-h-0 min-w-0 flex-1 overflow-hidden">
            <LookPage>
              <Outlet />
            </LookPage>
          </main>
        }
        tabbar={<TabBar />}
      />
      <LookOff />
      <Announcer />
    </div>
  )
}

/** Links from before VMs were called computers. */
function OldVmLink() {
  const { id } = useParams()
  return <Navigate to={`/computers/${id}`} replace />
}

export default function App() {
  return (
    <>
      <Pages />
      <Dialogs />
      <FieldErrors />
    </>
  )
}

function Pages() {
  return (
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route path="/app-auth" element={<AppAuth />} />
      <Route path="/connect-browser" element={<ConnectBrowser />} />
      <Route element={<Shell />}>
        <Route index element={<Overview />} />
        <Route path="agents" element={<Agents />} />
        <Route path="agents/:id" element={<AgentDetail />} />
        <Route path="skills" element={<Skills />} />
        <Route path="skills/:id" element={<SkillPage />} />
        <Route path="chat" element={<Chat />} />
        <Route path="chat/:sessionId" element={<Chat />} />
        <Route path="chat/room/:roomId" element={<Chat />} />
        <Route path="artifacts" element={<Artifacts />} />
        <Route path="artifacts/:id" element={<ArtifactPage />} />
        <Route path="widgets" element={<Widgets />} />
        <Route path="accounts" element={<Accounts />} />
        <Route path="channels" element={<Navigate to="/accounts" replace />} />
        <Route path="computers" element={<Vms />} />
        <Route path="computers/:id" element={<VmDetail />} />
        <Route path="vms" element={<Navigate to="/computers" replace />} />
        <Route path="vms/:id" element={<OldVmLink />} />
        <Route path="automation" element={<Automation />} />
        <Route path="approvals" element={<Approvals />} />
        <Route path="more" element={<More />} />
        <Route path="members" element={<Members />} />
        <Route path="providers" element={<Providers />} />
        <Route path="providers/rules/:id" element={<RuleEditor />} />
        <Route path="plugins" element={<Plugins />} />
        <Route path="email" element={<Email />} />
        <Route path="vault" element={<Vault />} />
        <Route path="storage" element={<Storage />} />
        <Route path="keys" element={<ApiKeys />} />
        <Route path="themes" element={<Themes />} />
        <Route path="themes/:id" element={<ThemeEditor />} />
        <Route path="p/:plugin/:name/*" element={<PluginPage />} />
        <Route path="nodes" element={<Nodes />} />
        <Route path="audit" element={<AuditLog />} />
        <Route path="settings" element={<Navigate to="/settings/email" replace />} />
        <Route path="settings/email" element={<SystemEmail />} />
        <Route path="settings/files" element={<SystemFiles />} />
        <Route path="settings/signup" element={<SystemSignup />} />
        <Route path="settings/updates" element={<Updates />} />
        <Route path="updates" element={<Navigate to="/settings/updates" replace />} />
        <Route path="system-email" element={<Navigate to="/settings/email" replace />} />
        <Route path="*" element={<Navigate to="/" replace />} />
      </Route>
    </Routes>
  )
}
