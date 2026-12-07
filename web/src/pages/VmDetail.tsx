import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Bot, File, Folder, Play, RotateCw, Square, SquareTerminal, Trash2, ArrowUp } from 'lucide-react'
import { useCallback, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, del, post, type Vm } from '../api'
import { shortImage } from '../components/Choice'
import { Page } from '../components/Page'
import { TerminalView } from '../components/TerminalView'
import { Button, Empty, ErrorText, IconButton, PageHeader, Panel, Status, Tabs, Tag, Td, Th } from '../components/ui'
import { VncView } from '../components/VncView'
import { useOrg } from '../ctx'
import { ago, clock, duration, mem } from '../format'

type Tab = 'terminal' | 'desktop' | 'files' | 'activity'

export default function VmDetail() {
  const { id } = useParams()
  const [params, setParams] = useSearchParams()
  const tab = (params.get('tab') as Tab) ?? 'terminal'
  const { org, me } = useOrg()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [size, setSize] = useState('')
  const onSize = useCallback((s: string) => setSize(s), [])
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
      nav('/vms')
    },
  })
  const v = vm.data
  if (vm.error) return <Page><ErrorText error={vm.error} /></Page>
  if (!v) return <Page><p className="text-fg-3">Loading…</p></Page>
  const canUse = v.can_manage && v.status === 'running'
  const team = org.teams.find((t) => t.id === v.team_id)?.name ?? (v.team_id ? 'other team' : 'Organization')

  return (
    <Page className="flex flex-col">
      <PageHeader
        crumbs={[{ label: 'VMs', onClick: () => nav('/vms') }, { label: v.name }]}
        title={<span className="font-mono">{v.name}</span>}
        status={<Status status={v.status} />}
        actions={
          v.can_manage && (
            <>
              <Button icon={<RotateCw size={15} />} disabled={power.isPending || v.status !== 'running'} onClick={() => power.mutate('restart')}>
                Restart
              </Button>
              {v.status === 'stopped' || v.status === 'error' ? (
                <Button icon={<Play size={15} />} disabled={power.isPending} onClick={() => power.mutate('start')}>
                  Start
                </Button>
              ) : (
                <Button icon={<Square size={14} />} disabled={power.isPending || v.status !== 'running'} onClick={() => power.mutate('stop')}>
                  Stop
                </Button>
              )}
              <IconButton title="Delete VM" onClick={() => confirm(`Delete ${v.name}? Its disk is destroyed.`) && remove.mutate()}>
                <Trash2 size={15} />
              </IconButton>
            </>
          )
        }
      />
      {(power.error || remove.error || v.error) && (
        <div className="mt-4">
          <ErrorText error={power.error ?? remove.error ?? v.error} />
        </div>
      )}
      <div className="mt-6">
        <Tabs
          value={tab}
          onChange={(t) => setParams({ tab: t }, { replace: true })}
          tabs={[
            { id: 'terminal', label: 'Terminal' },
            { id: 'desktop', label: 'Desktop' },
            { id: 'files', label: 'Files' },
            { id: 'activity', label: 'Activity' },
          ]}
        />
      </div>
      <div className="mt-4 grid min-h-[560px] flex-1 grid-cols-[1fr_320px] gap-6">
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
          {tab === 'files' && (canUse ? <Files vmId={v.id} /> : <Unavailable vm={v} />)}
          {tab === 'activity' && <Activity vm={v} />}
        </div>
        <div className="flex flex-col gap-6">
          <Panel title="Details" bodyClass="px-4 py-2">
            {(
              [
                ['Node', v.node_name ?? '—'],
                ['Image', shortImage(v.image, me.default_image)],
                ['Spec', `${v.cpus} vCPU · ${mem(v.memory_mb)}`],
                ['Team', team],
                ['Created', `${clock(v.created_at)} · ${v.created_by_agent_name ? `agent ${v.created_by_agent_name}` : (v.created_by_name ?? '—')}`],
              ] as const
            ).map(([k, val]) => (
              <div key={k} className="flex justify-between gap-3 py-2 text-[13px]">
                <span className="text-fg-2">{k}</span>
                <span className="truncate font-mono text-[12.5px]">{val}</span>
              </div>
            ))}
          </Panel>
          <Panel title="Attached agents">
            {v.agents.length === 0 && <p className="px-4 py-3 text-[13px] text-fg-3">No agent uses this VM yet. Attach it from an agent's settings.</p>}
            {v.agents.map((a) => (
              <button key={a.id} onClick={() => nav(`/agents/${a.id}`)} className="flex w-full cursor-pointer items-center gap-2 border-b border-line px-4 py-3 text-left text-[14px] last:border-b-0 hover:bg-surface/50">
                <Bot size={15} className="text-fg-2" /> {a.name}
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
    <Empty title={vm.can_manage ? `VM is ${vm.status}` : 'View only'}>
      {vm.can_manage ? (vm.status === 'creating' ? 'It is being provisioned on its node.' : 'Start the VM to use it.') : 'You need manage rights on this VM to open its terminal, desktop or files.'}
    </Empty>
  )
}

interface Entry {
  name: string
  is_dir: boolean
  size: number
  modified: number
}

function Files({ vmId }: { vmId: string }) {
  const [path, setPath] = useState('.')
  const [open, setOpen] = useState<string | null>(null)
  const list = useQuery({ queryKey: ['files', vmId, path], queryFn: () => api<{ path: string; entries: Entry[] }>(`/api/vms/${vmId}/files?path=${encodeURIComponent(path)}`) })
  const file = useQuery({ queryKey: ['file', vmId, open], queryFn: () => api<{ text: string; images: { media_type: string; data: string }[]; is_error: boolean }>(`/api/vms/${vmId}/files/content?path=${encodeURIComponent(open!)}`), enabled: !!open })
  const join = (n: string) => (path === '.' ? n : `${path.replace(/\/$/, '')}/${n}`)
  const up = () => setPath(path === '.' || path === '/' ? path : path.includes('/') ? path.slice(0, path.lastIndexOf('/')) || '/' : '.')
  const entries = [...(list.data?.entries ?? [])].sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || a.name.localeCompare(b.name))

  return (
    <div className="grid h-full min-h-0 grid-cols-[280px_1fr]">
      <div className="flex min-h-0 flex-col border-r border-line">
        <div className="flex h-[34px] items-center gap-2 border-b border-line px-3">
          <button className="cursor-pointer text-fg-3 hover:text-fg" onClick={up} title="Up">
            <ArrowUp size={14} />
          </button>
          <span className="truncate font-mono text-[11.5px] text-fg-2" title={list.data?.path}>
            {list.data?.path ?? path}
          </span>
        </div>
        <div className="flex-1 overflow-y-auto">
          {list.error && <div className="p-3"><ErrorText error={list.error} /></div>}
          {entries.map((e) => (
            <button key={e.name} onClick={() => (e.is_dir ? (setPath(join(e.name)), setOpen(null)) : setOpen(join(e.name)))} className="flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left font-mono text-[12.5px] hover:bg-surface">
              {e.is_dir ? <Folder size={14} className="text-fg-2" /> : <File size={14} className="text-fg-3" />}
              <span className="truncate">{e.name}</span>
              {!e.is_dir && <span className="ml-auto text-[11px] text-fg-3">{e.size < 1024 ? `${e.size} B` : `${Math.round(e.size / 1024)} KB`}</span>}
            </button>
          ))}
          {list.data && entries.length === 0 && <p className="px-3 py-3 text-[12.5px] text-fg-3">Empty directory</p>}
        </div>
      </div>
      <div className="min-h-0 overflow-auto bg-[#050505] p-4">
        {!open && <p className="font-mono text-[12px] text-fg-3">Select a file to view it.</p>}
        {file.data?.images.map((i, k) => <img key={k} src={`data:${i.media_type};base64,${i.data}`} className="max-w-full" />)}
        {file.data && <pre className={`font-mono text-[12px] leading-relaxed whitespace-pre ${file.data.is_error ? 'text-err' : 'text-fg-2'}`}>{file.data.text}</pre>}
        {file.error && <ErrorText error={file.error} />}
      </div>
    </div>
  )
}

function Activity({ vm }: { vm: Vm }) {
  const nav = useNavigate()
  const calls = vm.recent_tool_calls ?? []
  if (calls.length === 0) return <Empty title="No tool calls yet">Tool calls agents run on this VM appear here.</Empty>
  return (
    <div className="overflow-y-auto">
      <table className="w-full table-fixed">
        <thead>
          <tr>
            <Th className="w-[120px]">Tool</Th>
            <Th className="w-[120px]">Agent</Th>
            <Th>Output</Th>
            <Th className="w-[80px]">Time</Th>
            <Th className="w-[70px]">Age</Th>
          </tr>
        </thead>
        <tbody>
          {calls.map((c, i) => (
            <tr key={i} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/chat/${c.session_id}`)}>
              <Td>
                <Tag tone={c.is_error ? 'err' : undefined}>{c.tool}</Tag>
              </Td>
              <Td className="truncate">{c.agent}</Td>
              <Td className="truncate font-mono text-[12px] text-fg-2">{c.summary}</Td>
              <Td className="font-mono text-[12px] text-fg-3">{duration(c.duration_ms)}</Td>
              <Td className="font-mono text-[12px] text-fg-3">{ago(c.at)}</Td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
