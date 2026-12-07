import { Navigate, Outlet, Route, Routes } from 'react-router-dom'
import { ApiError } from './api'
import { Sidebar } from './components/Sidebar'
import { OrgProvider, useMe } from './ctx'
import AgentDetail from './pages/AgentDetail'
import Agents from './pages/Agents'
import ApiKeys from './pages/ApiKeys'
import AuditLog from './pages/AuditLog'
import Automation from './pages/Automation'
import Chat from './pages/Chat'
import Login from './pages/Login'
import Members from './pages/Members'
import Nodes from './pages/Nodes'
import Overview from './pages/Overview'
import Providers from './pages/Providers'
import VmDetail from './pages/VmDetail'
import Vms from './pages/Vms'

function Shell() {
  const me = useMe()
  if (me.isLoading) return <div className="flex h-full items-center justify-center text-fg-3">Loading…</div>
  if (me.error instanceof ApiError && me.error.status === 401) return <Navigate to="/login" replace />
  if (!me.data) return <div className="flex h-full items-center justify-center text-err">Cannot reach the server.</div>
  if (me.data.orgs.length === 0) return <div className="flex h-full items-center justify-center text-fg-2">You are not in any organization yet. Ask an admin to add you.</div>
  return (
    <OrgProvider me={me.data}>
      <div className="flex h-full">
        <Sidebar />
        <main className="min-w-0 flex-1 overflow-hidden">
          <Outlet />
        </main>
      </div>
    </OrgProvider>
  )
}

export default function App() {
  return (
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route element={<Shell />}>
        <Route index element={<Overview />} />
        <Route path="agents" element={<Agents />} />
        <Route path="agents/:id" element={<AgentDetail />} />
        <Route path="chat" element={<Chat />} />
        <Route path="chat/:sessionId" element={<Chat />} />
        <Route path="vms" element={<Vms />} />
        <Route path="vms/:id" element={<VmDetail />} />
        <Route path="automation" element={<Automation />} />
        <Route path="members" element={<Members />} />
        <Route path="providers" element={<Providers />} />
        <Route path="keys" element={<ApiKeys />} />
        <Route path="nodes" element={<Nodes />} />
        <Route path="audit" element={<AuditLog />} />
        <Route path="*" element={<Navigate to="/" replace />} />
      </Route>
    </Routes>
  )
}
