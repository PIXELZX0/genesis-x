import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Camera, File, Folder, LoaderCircle, Play, RotateCw, Send, Square, SquareTerminal, Trash2, ArrowUp, UserPlus } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, del, fileSize, post, type Transfer, type Vm } from '../api'
import { AgentCharacter } from '../components/Character'
import { shortImage } from '../components/Choice'
import { Page } from '../components/Page'
import { TerminalView, VncView } from '../components/LazyViews'
import { askConfirm } from '../components/dialogs'
import { Select } from '../components/Select'
import { Button, Empty, ErrorText, Field, IconButton, Input, Modal, PageHeader, Panel, Status, Tabs, Tag, Td, Th, Table, RowLink } from '../components/ui'
import { VmAgentsModal } from '../components/VmAgents'
import { useOrg } from '../ctx'
import { ago, clock, duration, mem } from '../format'
import { t, tr } from '../i18n'
import { Snapshots, TakeSnapshot } from './VmSnapshots'

type Tab = 'terminal' | 'desktop' | 'files' | 'activity' | 'snapshots'

export default function VmDetail() {
  const { id } = useParams()
  const [params, setParams] = useSearchParams()
  const tab = (params.get('tab') as Tab) ?? 'terminal'
  const { org, me } = useOrg()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [size, setSize] = useState('')
  const [snapping, setSnapping] = useState(false)
  const [assigning, setAssigning] = useState(false)
  const onSize = useCallback((s: string) => setSize(s), [])
  // Next to the computer itself, not after it.
  useEffect(() => {
    if (tab === 'terminal') TerminalView.load()
    if (tab === 'desktop') VncView.load()
  }, [tab])
  const vm = useQuery({ queryKey: ['vm', id], queryFn: () => api<Vm>(`/api/vms/${id}`), refetchInterval: 5000 })
  const power = useMutation({
    mutationFn: (action: string) => post(`/api/vms/${id}/power`, { action }),
    onSettled: () => {
      qc.invalidateQueries({ queryKey: ['vm', id] })
      qc.invalidateQueries({ queryKey: ['vms'] })
    },
  })
  const remove = useMutation({
    mutationFn: () => del(`/api/vms/${id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['vms'] })
      nav('/computers')
    },
  })
  const v = vm.data
  if (vm.error) return <Page><ErrorText error={vm.error} /></Page>
  if (!v) return <Page><p className="text-fg-3">{t('app.loading')}</p></Page>
  const canUse = v.can_manage && v.status === 'running'
  const team = org.teams.find((tm) => tm.id === v.team_id)?.name ?? (v.team_id ? t('vm.otherTeam') : t('vm.organization'))

  return (
    <Page className="flex flex-col">
      <PageHeader
        crumbs={[{ label: t('nav.vms'), onClick: () => nav('/computers') }, { label: v.name }]}
        title={<span className="font-mono">{v.name}</span>}
        status={<Status status={v.status} />}
        actions={
          v.can_manage && (
            <>
              {v.kind !== 'host' && (
                <Button icon={<Camera size={15} />} disabled={!['running', 'stopped'].includes(v.status)} onClick={() => setSnapping(true)}>
                  {t('snap.take')}
                </Button>
              )}
              <Button icon={<RotateCw size={15} />} disabled={power.isPending || v.status !== 'running'} onClick={() => power.mutate('restart')}>
                {t('vm.restart')}
              </Button>
              {v.status === 'stopped' || v.status === 'error' ? (
                <Button icon={<Play size={15} />} disabled={power.isPending} onClick={() => power.mutate('start')}>
                  {t('vm.start')}
                </Button>
              ) : (
                <Button icon={<Square size={14} />} disabled={power.isPending || v.status !== 'running'} onClick={() => power.mutate('stop')}>
                  {t('vm.stop')}
                </Button>
              )}
              <IconButton title={t('vm.delete')} onClick={async () => (await askConfirm(t('vm.deleteConfirm', { name: v.name }), t('vm.delete'))) && remove.mutate()}>
                <Trash2 size={15} />
              </IconButton>
            </>
          )
        }
      />
      {assigning && <VmAgentsModal vm={v} onClose={() => setAssigning(false)} />}
      {snapping && <TakeSnapshot vm={v} onClose={() => setSnapping(false)} onTaken={() => (setSnapping(false), setParams({ tab: 'snapshots' }, { replace: true }))} />}
      {(power.error || remove.error || v.error) && (
        <div className="mt-4">
          <ErrorText error={power.error ?? remove.error ?? v.error} />
        </div>
      )}
      <div className="mt-6">
        <Tabs
          value={tab}
          onChange={(id) => setParams({ tab: id }, { replace: true })}
          tabs={[
            { id: 'terminal', label: t('vm.tab.terminal') },
            { id: 'desktop', label: t('vm.tab.desktop') },
            { id: 'files', label: t('vm.tab.files') },
            { id: 'activity', label: t('vm.tab.activity') },
            { id: 'snapshots', label: t('vm.tab.snapshots') },
          ]}
        />
      </div>
      {/* Side by side, both are as high as the window leaves: a long list of agents scrolls, it does not stretch the screen next to it. */}
      <div className="mt-4 grid min-h-[560px] flex-1 grid-cols-1 grid-rows-[minmax(420px,70dvh)_auto] lg:grid-rows-[minmax(0,1fr)] lg:grid-cols-[minmax(0,1fr)_320px] gap-6">
        <div className="flex min-h-0 flex-col overflow-hidden rounded-ui border border-line">
          {tab === 'terminal' && (
            <>
              <div className="flex h-[30px] items-center justify-between border-b border-line bg-surface/60 px-3 font-mono text-[11.5px] text-fg-3">
                <span className="flex items-center gap-2">
                  <SquareTerminal size={13} /> {v.name}
                </span>
                <span>xterm{size && ` · ${size}`}</span>
              </div>
              <div className="min-h-0 flex-1">{canUse ? <TerminalView vmId={v.id} onSize={onSize} /> : <Unavailable vm={v} />}</div>
            </>
          )}
          {tab === 'desktop' && (canUse ? <VncView vmId={v.id} label={v.name} /> : <Unavailable vm={v} />)}
          {tab === 'files' && (canUse ? <Files vm={v} /> : <Unavailable vm={v} />)}
          {tab === 'activity' && <Activity vm={v} />}
          {tab === 'snapshots' && <Snapshots vm={v} />}
        </div>
        <div className="flex flex-col gap-6 lg:min-h-0">
          <Panel title={t('vm.details')} className="shrink-0" bodyClass="px-4 py-2">
            {(
              [
                [t('common.node'), v.node_name ?? '—'],
                v.kind === 'host' ? [t('vm.kind'), t('vm.kindHost')] : [t('newVm.image'), shortImage(v.image, me.default_image)],
                [t('col.spec'), `${v.cpus} vCPU · ${mem(v.memory_mb)}`],
                [t('common.team'), team],
                [t('col.created'), `${clock(v.created_at)} · ${v.created_by_agent_name ? t('vm.createdByAgent', { name: v.created_by_agent_name }) : (v.created_by_name ?? '—')}`],
              ] as const
            ).map(([k, val]) => (
              <div key={k} className="flex justify-between gap-3 py-2 text-[13px]">
                <span className="text-fg-2">{k}</span>
                <span className="truncate font-mono text-[12.5px]">{val}</span>
              </div>
            ))}
          </Panel>
          <Panel
            title={t('vm.attached')}
            className="lg:flex lg:min-h-0 lg:flex-col"
            bodyClass="lg:min-h-0 lg:overflow-y-auto"
            action={
              <button type="button" onClick={() => setAssigning(true)} className="flex cursor-pointer items-center gap-1.5 text-[12.5px] text-fg-2 hover:text-fg">
                <UserPlus size={13} /> {t('vmAgents.assign')}
              </button>
            }
          >
            {v.agents.length === 0 && <p className="px-4 py-3 text-[13px] text-fg-3">{t('vm.noAgents')}</p>}
            {v.agents.map((a) => (
              <button key={a.id} onClick={() => nav(`/agents/${a.id}`)} className="flex w-full cursor-pointer items-center gap-2 border-b border-line px-4 py-3 text-left text-[14px] last:border-b-0 hover:bg-surface/50">
                <AgentCharacter id={a.id} size={24} /> {a.name}
              </button>
            ))}
          </Panel>
        </div>
      </div>
    </Page>
  )
}

function Unavailable({ vm }: { vm: Vm }) {
  return (
    <Empty title={vm.can_manage ? t('vm.isStatus', { status: tr('status', vm.status) }) : t('vm.viewOnly')}>
      {vm.can_manage ? (vm.status === 'creating' ? t('vm.provisioning') : t('vm.startToUse')) : t('vm.needManage')}
    </Empty>
  )
}

interface Entry {
  name: string
  is_dir: boolean
  size: number
  modified: number
}

function Files({ vm }: { vm: Vm }) {
  const vmId = vm.id
  const [path, setPath] = useState('.')
  const [open, setOpen] = useState<string | null>(null)
  const [sending, setSending] = useState<{ path: string; name: string; dir: boolean; size: number | null } | null>(null)
  const list = useQuery({ queryKey: ['files', vmId, path], queryFn: () => api<{ path: string; entries: Entry[] }>(`/api/vms/${vmId}/files?path=${encodeURIComponent(path)}`) })
  const file = useQuery({ queryKey: ['file', vmId, open], queryFn: () => api<{ text: string; images?: { media_type: string; data: string }[]; is_error: boolean }>(`/api/vms/${vmId}/files/content?path=${encodeURIComponent(open!)}`), enabled: !!open })
  const join = (n: string) => (path === '.' ? n : `${path.replace(/\/$/, '')}/${n}`)
  const up = () => setPath(path === '.' || path === '/' ? path : path.includes('/') ? path.slice(0, path.lastIndexOf('/')) || '/' : '.')
  const entries = [...(list.data?.entries ?? [])].sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || a.name.localeCompare(b.name))

  return (
    <div className="grid h-full min-h-0 grid-cols-1 grid-rows-[minmax(0,2fr)_minmax(0,3fr)] sm:grid-cols-[280px_minmax(0,1fr)] sm:grid-rows-none">
      <div className="flex min-h-0 flex-col border-line max-sm:border-b sm:border-r">
        <div className="flex h-[34px] items-center gap-2 border-b border-line px-3">
          <button type="button" className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={up} title={t('files.up')} aria-label={t('files.up')}>
            <ArrowUp size={14} />
          </button>
          <span className="truncate font-mono text-[11.5px] text-fg-2" title={list.data?.path}>
            {list.data?.path ?? path}
          </span>
        </div>
        <div className="flex-1 overflow-y-auto">
          {list.error && <div className="p-3"><ErrorText error={list.error} /></div>}
          {entries.map((e) => (
            <div key={e.name} className={`group flex items-center ${open === join(e.name) ? 'bg-surface' : 'hover:bg-surface'}`}>
              <button onClick={() => (e.is_dir ? (setPath(join(e.name)), setOpen(null)) : setOpen(join(e.name)))} className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 py-1.5 pr-3 pl-3 text-left font-mono text-[12.5px] group-hover:pr-2">
                {e.is_dir ? <Folder size={14} className="shrink-0 text-fg-2" /> : <File size={14} className="shrink-0 text-fg-3" />}
                <span className="truncate">{e.name}</span>
                {!e.is_dir && <span className="ml-auto text-[11px] text-fg-3">{fileSize(e.size)}</span>}
              </button>
              <button type="button" title={t('transfer.send')} aria-label={`${e.name}: ${t('transfer.send')}`} className="hit mr-3 cursor-pointer text-fg-3 opacity-0 group-hover:opacity-100 hover:text-fg focus-visible:opacity-100 pointer-coarse:opacity-100" onClick={() => setSending({ path: join(e.name), name: e.name, dir: e.is_dir, size: e.is_dir ? null : e.size })}>
                <Send size={13} />
              </button>
            </div>
          ))}
          {list.data && entries.length === 0 && <p className="px-3 py-3 text-[12.5px] text-fg-3">{t('files.empty')}</p>}
        </div>
      </div>
      <div className="flex min-h-0 flex-col bg-[#050505]">
        {open && (
          <div className="flex h-[34px] shrink-0 items-center gap-2 border-b border-line bg-bg px-3">
            <File size={13} className="shrink-0 text-fg-3" />
            <span className="truncate font-mono text-[11.5px] text-fg-2">{open}</span>
            {(() => {
              const e = entries.find((x) => join(x.name) === open)
              return (
                <>
                  {e && <span className="shrink-0 font-mono text-[11px] text-fg-3">{fileSize(e.size)}</span>}
                  <Button size="sm" className="ml-auto shrink-0" icon={<Send size={12} />} onClick={() => setSending({ path: open, name: open.split('/').pop() ?? open, dir: false, size: e?.size ?? null })}>
                    {t('transfer.send')}
                  </Button>
                </>
              )
            })()}
          </div>
        )}
        <div className="min-h-0 flex-1 overflow-auto p-4">
          {!open && <p className="font-mono text-[12px] text-fg-3">{t('files.select')}</p>}
          {file.data?.images?.map((i, k) => <img key={k} src={`data:${i.media_type};base64,${i.data}`} className="max-w-full" />)}
          {file.data && <pre className={`font-mono text-[12px] leading-relaxed whitespace-pre ${file.data.is_error ? 'text-err' : 'text-fg-2'}`}>{file.data.text}</pre>}
          {file.error && <ErrorText error={file.error} />}
        </div>
      </div>
      {sending && <SendModal vm={vm} item={sending} base={list.data?.path ?? ''} onClose={() => setSending(null)} />}
    </div>
  )
}

/** Copies a file or folder to another computer, and follows the copy. */
function SendModal({ vm, item, base, onClose }: { vm: Vm; item: { path: string; name: string; dir: boolean; size: number | null }; base: string; onClose: () => void }) {
  const { org } = useOrg()
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => api<Vm[]>(`/api/orgs/${org.id}/vms`) })
  const targets = (vms.data ?? []).filter((x) => x.id !== vm.id && x.can_manage && x.status === 'running')
  const [to, setTo] = useState('')
  const target = targets.find((x) => x.id === to) ?? targets[0]
  // The path as the list showed it, absolute when the list knows where it is.
  const abs = base && !item.path.startsWith('/') ? `${base.replace(/\/$/, '')}/${item.name}` : item.path
  const [toPath, setToPath] = useState(`~/${item.name}`)
  const [id, setId] = useState<string | null>(null)
  const start = useMutation({
    mutationFn: () => post<Transfer>(`/api/vms/${vm.id}/transfers`, { path: abs, to_vm: target!.id, to_path: toPath.trim() }),
    onSuccess: (r) => setId(r.id),
  })
  const job = useQuery({
    queryKey: ['transfer', id],
    queryFn: () => api<Transfer>(`/api/transfers/${id}`),
    enabled: !!id,
    refetchInterval: (q) => (q.state.data?.status === 'running' || !q.state.data ? 1000 : false),
  })
  const j = job.data
  const pct = j?.size ? Math.min(100, Math.round((j.done / j.size) * 100)) : 0
  return (
    <Modal
      title={t('transfer.title')}
      subtitle={t('transfer.sub', { name: vm.name })}
      width={480}
      onClose={onClose}
      footer={
        id ? (
          <Button onClick={onClose}>{t('common.close')}</Button>
        ) : (
          <>
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button variant="primary" icon={<Send size={14} />} disabled={!target || !toPath.trim() || start.isPending} onClick={() => start.mutate()}>
              {t('transfer.go')}
            </Button>
          </>
        )
      }
    >
      {!id ? (
        <>
          <Field group label={t('transfer.from')}>
            <div className="flex items-center gap-2.5 rounded-ui border border-line bg-surface px-3 py-2.5">
              {item.dir ? <Folder size={14} className="shrink-0 text-fg-2" /> : <File size={14} className="shrink-0 text-fg-2" />}
              <span className="min-w-0 flex-1">
                <span className="block truncate font-mono text-[13px]">{item.name}{item.dir && '/'}</span>
                <span className="block truncate font-mono text-[11.5px] text-fg-3">
                  {vm.name} · {abs}
                </span>
              </span>
              {item.size != null && <span className="shrink-0 font-mono text-[11.5px] text-fg-3">{fileSize(item.size)}</span>}
            </div>
          </Field>
          <Field label={t('transfer.to')} hint={t('transfer.toHint')}>
            <Select search value={target?.id ?? ''} onChange={setTo} disabled={targets.length === 0} placeholder={t('transfer.noTargets')} options={targets.map((x) => ({ value: x.id, label: x.name, hint: x.node_name ?? x.status }))} />
          </Field>
          <Field label={t('transfer.path', { name: target?.name ?? '…' })} hint={t('transfer.pathHint')}>
            <Input mono value={toPath} onChange={(e) => setToPath(e.target.value)} />
          </Field>
          <ErrorText error={start.error} />
        </>
      ) : (
        <div className="flex flex-col gap-3">
          <div className="flex items-start gap-2.5">
            {j?.status === 'running' || !j ? <LoaderCircle size={14} className="mt-0.5 shrink-0 animate-spin text-fg-2" /> : <Send size={14} className={`mt-0.5 shrink-0 ${j.status === 'done' ? 'text-ok' : 'text-err'}`} />}
            <span className="min-w-0">
              <span className="block text-[13px] font-medium">
                {!j || j.status === 'running' ? t('transfer.copying', { name: `${item.name}${item.dir ? '/' : ''}`, to: target?.name ?? '' }) : j.status === 'done' ? t('transfer.done', { to: j.to }) : t('transfer.failed')}
              </span>
              <span className="block truncate font-mono text-[11.5px] text-fg-3">
                {j?.from_path ?? abs} → {j?.result_path ?? toPath}
              </span>
            </span>
          </div>
          {j?.status !== 'failed' && (
            <>
              <div className="h-1 overflow-hidden rounded-full bg-line">
                <div className="h-full bg-fg transition-all" style={{ width: `${j?.status === 'done' ? 100 : pct}%` }} />
              </div>
              <div className="flex justify-between font-mono text-[11.5px]">
                <span className="text-fg-2">{j?.size != null ? t('transfer.progress', { done: fileSize(j.done), size: fileSize(j.size) }) : t('transfer.preparing')}</span>
                <span className="text-fg-3">{j?.status === 'done' ? '100%' : `${pct}%`}</span>
              </div>
            </>
          )}
          {j?.status === 'failed' && <p className="text-[12.5px] text-err">{j.error}</p>}
          {j?.status !== 'done' && j?.status !== 'failed' && <p className="text-[12px] leading-snug text-fg-3">{t('transfer.note')}</p>}
        </div>
      )}
    </Modal>
  )
}

function Activity({ vm }: { vm: Vm }) {
  const nav = useNavigate()
  const calls = vm.recent_tool_calls ?? []
  if (calls.length === 0) return <Empty title={t('vm.noCalls')}>{t('vm.noCallsBody')}</Empty>
  return (
    <div className="overflow-y-auto">
      <Table>
        <thead>
          <tr>
            <Th className="w-[120px]">{t('col.tool')}</Th>
            <Th className="w-[120px]">{t('col.agent')}</Th>
            <Th>{t('col.output')}</Th>
            <Th className="w-[80px]">{t('col.time')}</Th>
            <Th className="w-[70px]">{t('col.age')}</Th>
          </tr>
        </thead>
        <tbody>
          {calls.map((c, i) => (
            <tr key={i} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/chat/${c.session_id}`)}>
              <Td>
                <Tag tone={c.is_error ? 'err' : undefined}>{c.tool}</Tag>
              </Td>
              <Td className="truncate">
                <RowLink to={`/chat/${c.session_id}`}>{c.agent}</RowLink>
              </Td>
              <Td className="truncate font-mono text-[12px] text-fg-2">
                <span className="truncate">{c.summary}</span>
              </Td>
              <Td className="font-mono text-[12px] text-fg-3">{duration(c.duration_ms)}</Td>
              <Td className="font-mono text-[12px] text-fg-3">{ago(c.at)}</Td>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  )
}
