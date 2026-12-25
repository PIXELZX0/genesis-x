import { lazy, Suspense } from 'react'
import { Navigate, Outlet, Route, Routes, useParams } from 'react-router-dom'
import { ApiError } from './api'
import { Announcer } from './components/a11y'
import { Dialogs } from './components/dialogs'
import { FieldErrors } from './components/FieldErrors'
import { Sidebar } from './components/Sidebar'
import { TabBar } from './components/TabBar'
import { OrgProvider, useMe } from './ctx'
import AgentDetail from './pages/AgentDetail'
import Agents from './pages/Agents'
import ApiKeys from './pages/ApiKeys'
import Approvals from './pages/Approvals'
import Accounts from './pages/Accounts'
import Skills, { SkillPage } from './pages/Skills'
import AuditLog from './pages/AuditLog'
import Automation from './pages/Automation'
import Chat from './pages/Chat'
import Artifacts, { ArtifactPage } from './pages/Artifacts'
import Login from './pages/Login'
import AppAuth from './pages/AppAuth'
import Members from './pages/Members'
import More from './pages/More'
import Nodes from './pages/Nodes'
import Email from './pages/Email'
import SystemEmail from './pages/SystemEmail'
import Updates from './pages/Updates'
import SystemFiles from './pages/SystemFiles'
import SystemSignup from './pages/SystemSignup'
import Overview from './pages/Overview'
import Plugins from './pages/Plugins'
import Providers from './pages/Providers'
import VmDetail from './pages/VmDetail'
import Vms from './pages/Vms'
import Vault from './pages/Vault'
import Storage from './pages/Storage'
import Widgets from './pages/Widgets'
import { t } from './i18n'
import { useRoomEvents } from './rooms'

/** With the canvas library, which no other page needs. */
const RuleEditor = lazy(() => import('./pages/RuleEditor'))

function Shell() {
  const me = useMe()
  if (me.isLoading) return <div className="flex h-full items-center justify-center text-fg-3">{t('app.loading')}</div>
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
  return (
    <div className="app-shell flex h-full flex-col pt-[env(safe-area-inset-top)] md:flex-row">
      <a href="#main" className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-ui focus:bg-ink focus:px-4 focus:py-2 focus:text-[14px] focus:font-medium focus:text-on-ink">
        {t('nav.skip')}
      </a>
      <Sidebar />
      <main id="main" tabIndex={-1} className="min-h-0 min-w-0 flex-1 overflow-hidden">
        <Outlet />
      </main>
      <TabBar />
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
        <Route
          path="providers/rules/:id"
          element={
            <Suspense fallback={null}>
              <RuleEditor />
            </Suspense>
          }
        />
        <Route path="plugins" element={<Plugins />} />
        <Route path="email" element={<Email />} />
        <Route path="vault" element={<Vault />} />
        <Route path="storage" element={<Storage />} />
        <Route path="keys" element={<ApiKeys />} />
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
