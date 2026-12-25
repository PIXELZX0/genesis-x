import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUpRight, CircleArrowUp, RefreshCw } from 'lucide-react'
import { useRef, useState, type ReactNode } from 'react'
import { api, post, type NodeUpdate, type UpdateInfo, type Updates as UpdatesData } from '../api'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Button, cx, Dot, Empty, ErrorText, Panel, Status, Td, Th, Table } from '../components/ui'
import { SettingsShell } from './Settings'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t } from '../i18n'

/** An update the host has been asked for but not finished. */
const busy = (u: UpdateInfo | null | undefined) => !!u && (u.requested_at != null || u.state === 'running')

export default function Updates() {
  const { me } = useOrg()
  const qc = useQueryClient()
  const [checking, setChecking] = useState(false)
  const q = useQuery({
    queryKey: ['updates'],
    queryFn: () => api<UpdatesData>('/api/system/updates'),
    enabled: me.is_superadmin,
    // While an update runs the server restarts, so keep asking until it is back.
    refetchInterval: (query) => {
      const d = query.state.data
      return d && (busy(d.update) || d.nodes.some((n) => busy(n.update))) ? 3000 : 60000
    },
    retry: true,
  })
  const firstVersion = useRef<string | null>(null)
  if (q.data && firstVersion.current === null) firstVersion.current = q.data.version
  const check = async () => {
    setChecking(true)
    try {
      qc.setQueryData(['updates'], await api<UpdatesData>('/api/system/updates?refresh=true'))
    } finally {
      setChecking(false)
    }
  }
  const update = useMutation({ mutationFn: () => post('/api/system/updates', {}), onSuccess: () => qc.invalidateQueries({ queryKey: ['updates'] }) })
  const updateNode = useMutation({ mutationFn: (id: string) => post(`/api/nodes/${id}/update`, {}), onSuccess: () => qc.invalidateQueries({ queryKey: ['updates'] }) })
  const updateAll = useMutation({ mutationFn: () => post<{ requested: string[] }>('/api/nodes/update', {}), onSuccess: () => qc.invalidateQueries({ queryKey: ['updates'] }) })

  if (!me.is_superadmin) return <Page><Empty title={t('common.adminsOnly')}>{t('updates.adminsOnly')}</Empty></Page>
  const d = q.data
  const inProgress = busy(d?.update)
  const updatable = d?.nodes.filter((n) => n.can_update && !busy(n.update)).length ?? 0

  return (
    <SettingsShell
      tab="updates"
      actions={
        <Button icon={<RefreshCw size={15} className={cx(checking && 'animate-spin')} />} disabled={checking || !d} onClick={check}>
          {t('updates.check')}
        </Button>
      }
    >
      <p className="mt-4 text-[13px] text-fg-2">{t('updates.subtitle')}</p>
      {!inProgress && <ErrorText error={q.error} />}
      <ErrorText error={update.error ?? updateNode.error ?? updateAll.error} />
      {d && firstVersion.current && d.version !== firstVersion.current && (
        <div className="mt-6 flex items-center justify-between gap-4 rounded-ui border border-ok/40 bg-ok/5 px-4 py-3 text-[13px]">
          <span>{t('updates.reloadBody', { v: d.version })}</span>
          <Button size="sm" onClick={() => location.reload()}>
            {t('updates.reload')}
          </Button>
        </div>
      )}
      {d && (
        <div className="mt-4 flex flex-col gap-6">
          <Panel
            title={t('updates.controlPlane')}
            action={<span className="font-mono text-[11px] text-fg-3">{d.managed ? t('updates.meta', { channel: d.channel }) : t('updates.metaUnmanaged')}</span>}
          >
            <div className="flex items-center justify-between gap-6 p-4">
              <div className="flex items-center">
                <Stat label={t('updates.installed')}>{d.version}</Stat>
                <Stat label={t('updates.newest')}>
                  {d.latest?.version ?? '—'}
                  {d.newer && <span className="rounded-[4px] bg-ok/10 px-1.5 font-mono text-[11px] text-ok">{t('updates.new')}</span>}
                  {d.latest && (
                    <a href={d.latest.url} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 font-sans text-[12px] text-fg-2 hover:text-fg">
                      {t('updates.notes')}
                      <ArrowUpRight size={12} />
                    </a>
                  )}
                </Stat>
                {d.managed && <Stat label={t('updates.auto')}>{d.update?.auto_update && d.update.schedule ? t('updates.daily', { time: d.update.schedule }) : t('updates.off')}</Stat>}
                <Stat label={t('updates.checked')}>{t('updates.ago', { ago: ago(d.checked_at) })}</Stat>
              </div>
              {d.managed && d.newer && d.latest && (
                <Button variant="primary" icon={<CircleArrowUp size={15} />} disabled={inProgress || update.isPending} onClick={() => update.mutate()}>
                  {t('updates.updateTo', { v: d.latest.version })}
                </Button>
              )}
            </div>
            <div className="flex items-center gap-2 border-t border-line px-4 py-3 text-[12.5px] text-fg-2">
              <ControlStatus d={d} />
            </div>
          </Panel>

          <Panel
            title={t('nav.nodes')}
            action={
              <span className="flex items-center gap-3">
                <span className="font-mono text-[11px] text-fg-3">{t('updates.nodesMeta', { n: d.nodes.length, behind: d.nodes.filter((n) => n.newer).length })}</span>
                {updatable > 0 && (
                  <Button size="sm" icon={<CircleArrowUp size={13} />} disabled={updateAll.isPending} onClick={async () => (await askConfirm(t('updates.updateAllConfirm', { n: updatable, v: d.latest?.version ?? '' }), t('updates.updateAll', { n: updatable }), 'plain')) && updateAll.mutate()}>
                    {t('updates.updateAll', { n: updatable })}
                  </Button>
                )}
              </span>
            }
          >
            {d.nodes.length === 0 ? (
              <Empty title={t('nodes.none')}>{t('nodes.noneBody')}</Empty>
            ) : (
              <Table>
                <thead>
                  <tr>
                    <Th>{t('col.node')}</Th>
                    <Th className="w-[120px]">{t('updates.version')}</Th>
                    <Th className="w-[110px]">{t('col.status')}</Th>
                    <Th className="w-[150px]">{t('updates.auto')}</Th>
                    <Th className="w-[240px]">{t('updates.update')}</Th>
                  </tr>
                </thead>
                <tbody>
                  {d.nodes.map((n) => (
                    <tr key={n.id}>
                      <Td className="h-[50px] font-mono text-[13px]">{n.name}</Td>
                      <Td className="font-mono text-[12.5px]">{n.version ?? '—'}</Td>
                      <Td>
                        <Status status={n.status} />
                      </Td>
                      <Td className="font-mono text-[12px] text-fg-3">{n.update ? (n.update.auto_update && n.update.schedule ? t('updates.dailyShort', { time: n.update.schedule }) : t('updates.off')) : '—'}</Td>
                      <Td>
                        <NodeAction n={n} latest={d.latest?.version} pending={updateNode.isPending && updateNode.variables === n.id} onUpdate={() => updateNode.mutate(n.id)} />
                      </Td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            )}
          </Panel>

          {d.managed && (
            <Panel title={t('updates.log')} action={<span className="font-mono text-[11px] text-fg-3">update/update.log</span>}>
              <pre className="max-h-[320px] overflow-auto bg-[#050505] px-4 py-3 font-mono text-[12px] leading-[1.6] whitespace-pre-wrap text-fg-2">
                {d.log.join('\n').trim() || t('updates.logEmpty')}
              </pre>
            </Panel>
          )}
        </div>
      )}
    </SettingsShell>
  )
}

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="border-l border-line px-6 first:border-l-0 first:pl-0">
      <div className="text-[12px] text-fg-3">{label}</div>
      <div className="mt-1 flex items-center gap-2 font-mono text-[15px]">{children}</div>
    </div>
  )
}

function ControlStatus({ d }: { d: UpdatesData }) {
  const u = d.update
  if (!d.managed) return <Line status="idle">{t('updates.unmanaged')}</Line>
  if (u?.requested_at != null) return <Line status="pending">{t('updates.requested')}</Line>
  if (u?.state === 'running') return <Line status="pending">{t('updates.running', { from: u.from ?? '?', to: u.to ?? '?' })}</Line>
  if (u?.state === 'failed') return <Line status="failed">{t('updates.failed', { to: u.to ?? '?', at: ago(u.at), message: u.message ?? '' })}</Line>
  if (d.check_error) return <Line status="failed">{t('updates.checkError', { error: d.check_error })}</Line>
  if (d.newer) return <Line status="pending">{t('updates.available')}</Line>
  if (u?.state === 'done' && u.to === d.version) return <Line status="online">{t('updates.done', { to: d.version, ago: ago(u.at) })}</Line>
  return <Line status="online">{t('updates.current', { channel: d.channel })}</Line>
}

function Line({ status, children }: { status: string; children: ReactNode }) {
  return (
    <>
      <Dot status={status} />
      <span>{children}</span>
    </>
  )
}

function NodeAction({ n, latest, pending, onUpdate }: { n: NodeUpdate; latest?: string; pending: boolean; onUpdate: () => void }) {
  const muted = 'font-mono text-[12px] text-fg-3'
  if (!n.update) return <span className={muted}>{t('updates.nodeUnmanaged')}</span>
  if (n.update.requested_at != null) return <Status status="pending" label={t('updates.nodeRequested')} />
  if (n.update.state === 'running') return <Status status="pending" label={t('updates.nodeRunning', { to: n.update.to ?? latest ?? '?' })} />
  if (n.can_update && latest)
    return (
      <span className="flex items-center gap-3">
        <Button size="sm" disabled={pending} onClick={onUpdate}>
          {t('updates.updateTo', { v: latest })}
        </Button>
        {n.update.state === 'failed' && <span className="font-mono text-[11.5px] text-err" title={n.update.message ?? ''}>{t('updates.nodeFailed')}</span>}
      </span>
    )
  if (n.newer) return <span className={muted}>{t('updates.nodeOffline')}</span>
  return <span className={muted}>{t('updates.upToDate')}</span>
}
