import { useQuery, useQueryClient } from '@tanstack/react-query'
import { LayoutDashboard, Pencil, Plus } from 'lucide-react'
import { useState } from 'react'
import { api, put, type DashboardLayout } from '../api'
import { usePageTitle } from '../components/a11y'
import { HomeComposer } from '../components/HomeComposer'
import { NewAgentModal } from '../components/NewAgent'
import { NewVmModal } from '../components/NewVm'
import { Page } from '../components/Page'
import { Button, IconButton, PageHeader } from '../components/ui'
import { useOrg } from '../ctx'
import { active, Block, useAgents, useOverview, useUnread, useWaiting } from '../dashboard/blocks'
import { DashboardEditor } from '../dashboard/Editor'
import { placed, STANDARD } from '../dashboard/layout'
import { t } from '../i18n'

function greeting(name: string) {
  const h = new Date().getHours()
  return t(h < 5 ? 'home.night' : h < 12 ? 'home.morning' : h < 18 ? 'home.afternoon' : 'home.evening', { name })
}

/**
 * The home page: what waits for you, what is being worked on, what is done, and a place to hand
 * out the next task. Everyone arranges it for themselves.
 */
export default function Overview() {
  const { org, me } = useOrg()
  const qc = useQueryClient()
  const [modal, setModal] = useState<'vm' | 'agent' | null>(null)
  const [editing, setEditing] = useState(false)
  usePageTitle(t('nav.overview'))
  const key = ['dashboard', org.id]
  const mine = useQuery({ queryKey: key, queryFn: () => api<DashboardLayout | null>(`/api/orgs/${org.id}/dashboard`), staleTime: 60_000 })
  const d = useOverview()
  const waiting = useWaiting().length
  const unread = useUnread().length
  const working = d?.runs.filter(active).length
  const ready = useAgents().filter((a) => a.vms.length > 0)
  const layout = mine.data ?? STANDARD
  const summary = [waiting && t('home.nWaiting', { n: waiting }), working && t('home.nWorking', { n: working }), unread && t('home.nUnread', { n: unread })].filter(Boolean).join(' · ')

  if (editing)
    return (
      <DashboardEditor
        start={layout}
        onCancel={() => setEditing(false)}
        onSave={async (next) => {
          qc.setQueryData(key, await put<DashboardLayout | null>(`/api/orgs/${org.id}/dashboard`, next))
          setEditing(false)
        }}
      />
    )

  const column = (ids: string[]) => ids.map((id) => <Block key={id} id={id} />)
  return (
    <div className="flex h-full flex-col">
      <Page className="!h-auto min-h-0 flex-1">
        <PageHeader
          title={<span className="whitespace-normal">{greeting(me.name)}</span>}
          subtitle={d ? summary || t('home.allQuiet') : t('app.loading')}
          actions={
            <>
              <IconButton title={t('dashboard.edit')} onClick={() => setEditing(true)} disabled={mine.isLoading}>
                <Pencil size={15} aria-hidden />
              </IconButton>
              <div className="hidden gap-2 md:flex">
                <Button icon={<Plus size={16} />} onClick={() => setModal('vm')}>
                  {t('common.newVm')}
                </Button>
                <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal('agent')}>
                  {t('common.newAgent')}
                </Button>
              </div>
            </>
          }
        />
        {/* Not before it is known which blocks they are, so that none show and go. */}
        {!mine.isLoading &&
          (placed(layout).length === 0 ? (
            <div className="mt-16 flex flex-col items-center gap-4 text-center text-fg-2">
              <LayoutDashboard size={26} aria-hidden className="text-fg-3" />
              {t('dashboard.empty')}
              <Button onClick={() => setEditing(true)}>{t('dashboard.edit')}</Button>
            </div>
          ) : (
            <div data-gx="dashboard" className={`mt-6 grid grid-cols-1 gap-8 lg:gap-6 ${layout.main.length && layout.side.length ? 'lg:grid-cols-[minmax(0,1fr)_320px]' : ''}`}>
              {layout.main.length > 0 && <div className="flex min-w-0 flex-col gap-8">{column(layout.main)}</div>}
              {layout.side.length > 0 && <aside className="flex min-w-0 flex-col gap-6">{column(layout.side)}</aside>}
            </div>
          ))}
      </Page>
      {layout.composer && ready.length > 0 && <HomeComposer agents={ready} />}
      {modal === 'vm' && <NewVmModal onClose={() => setModal(null)} />}
      {modal === 'agent' && <NewAgentModal onClose={() => setModal(null)} />}
    </div>
  )
}
