import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Camera, LoaderCircle, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, post, type Vm } from '../api'
import { askConfirm } from '../components/dialogs'
import { Button, Empty, ErrorText, Field, IconButton, Input, Modal, Td, Th, Table } from '../components/ui'
import { ago } from '../format'
import { t } from '../i18n'

export interface Snapshot {
  id: string
  name: string
  status: 'creating' | 'ready' | 'error'
  error: string | null
  size_bytes: number | null
  created_by: string | null
  created_at: string
}

interface SnapshotList {
  supported: boolean
  can_manage: boolean
  snapshots: Snapshot[]
}

export function bytes(n: number | null): string {
  if (n == null) return '—'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let i = 0
  let v = n
  while (v >= 1024 && i < units.length - 1) (v /= 1024), i++
  return `${i === 0 ? v : v.toFixed(1)} ${units[i]}`
}

export const useSnapshots = (vm: string) =>
  useQuery({
    queryKey: ['snapshots', vm],
    queryFn: () => api<SnapshotList>(`/api/vms/${vm}/snapshots`),
    refetchInterval: (q) => (q.state.data?.snapshots.some((s) => s.status === 'creating') ? 2000 : 15000),
  })

/** The Snapshots tab of a computer. */
export function Snapshots({ vm }: { vm: Vm }) {
  const qc = useQueryClient()
  const list = useSnapshots(vm.id)
  const done = () => {
    qc.invalidateQueries({ queryKey: ['snapshots', vm.id] })
    qc.invalidateQueries({ queryKey: ['vm', vm.id] })
  }
  const restore = useMutation({ mutationFn: (s: Snapshot) => post(`/api/vms/${vm.id}/snapshots/${s.id}/restore`), onSettled: done })
  const remove = useMutation({ mutationFn: (s: Snapshot) => del(`/api/vms/${vm.id}/snapshots/${s.id}`), onSettled: done })
  const d = list.data
  if (list.error) return <div className="p-4"><ErrorText error={list.error} /></div>
  if (!d) return null
  const note = <p className="border-t border-line px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('snap.note', { node: vm.node_name ?? '—' })}</p>
  if (!d.supported) return <Empty title={t('snap.unsupported')}>{vm.kind === 'host' ? t('snap.unsupportedHost') : t('snap.unsupportedNode')}</Empty>
  if (d.snapshots.length === 0)
    return (
      <div className="flex flex-1 flex-col">
        <Empty title={t('snap.none')}>{t('snap.noneBody')}</Empty>
        {note}
      </div>
    )
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Table>
          <thead>
            <tr>
              <Th>{t('col.name')}</Th>
              <Th className="w-[90px]">{t('snap.size')}</Th>
              <Th className="w-[110px]">{t('snap.taken')}</Th>
              <Th className="w-[110px]">{t('snap.by')}</Th>
              <Th className="w-[130px]" />
            </tr>
          </thead>
          <tbody>
            {d.snapshots.map((s) => (
              <tr key={s.id}>
                <Td>
                  <span className="flex items-center gap-2 font-mono text-[12.5px]">
                    <Camera size={13} className="shrink-0 text-fg-3" />
                    <span className="truncate">{s.name}</span>
                  </span>
                  {s.error && <p className="mt-1 truncate font-mono text-[11.5px] text-err" title={s.error}>{s.error}</p>}
                </Td>
                <Td className="font-mono text-[12px] text-fg-2">{bytes(s.size_bytes)}</Td>
                <Td className="text-[12.5px] text-fg-2">{ago(s.created_at)}</Td>
                <Td className="truncate text-[12.5px] text-fg-2">{s.created_by ?? '—'}</Td>
                <Td>
                  <div className="flex items-center justify-end gap-2">
                    {s.status === 'creating' && (
                      <span className="flex items-center gap-1.5 font-mono text-[11px] text-run">
                        <LoaderCircle size={13} className="animate-spin" /> {t('snap.taking')}
                      </span>
                    )}
                    {s.status === 'ready' && d.can_manage && (
                      <Button size="sm" disabled={restore.isPending} onClick={async () => (await askConfirm(t('snap.restoreConfirm', { name: s.name, vm: vm.name }), t('snap.restore'))) && restore.mutate(s)}>
                        {restore.isPending && restore.variables?.id === s.id ? t('snap.restoring') : t('snap.restore')}
                      </Button>
                    )}
                    {s.status !== 'creating' && d.can_manage && (
                      <IconButton title={t('common.delete')} onClick={async () => (await askConfirm(t('snap.deleteConfirm', { name: s.name }), t('common.delete'))) && remove.mutate(s)}>
                        <Trash2 size={14} />
                      </IconButton>
                    )}
                  </div>
                </Td>
              </tr>
            ))}
          </tbody>
        </Table>
        {(restore.error || remove.error) && (
          <div className="px-4 py-3">
            <ErrorText error={restore.error ?? remove.error} />
          </div>
        )}
      </div>
      {note}
    </div>
  )
}

export function TakeSnapshot({ vm, onClose, onTaken }: { vm: Vm; onClose: () => void; onTaken: () => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const take = useMutation({
    mutationFn: () => post(`/api/vms/${vm.id}/snapshots`, { name: name.trim() || undefined }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['snapshots', vm.id] })
      onTaken()
    },
  })
  return (
    <Modal
      title={t('snap.take')}
      subtitle={t('snap.takeSub', { name: vm.name })}
      onClose={onClose}
      footer={
        <>
          <ErrorText error={take.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={take.isPending} onClick={() => take.mutate()}>
            {t('snap.take')}
          </Button>
        </>
      }
    >
      <Field label={t('col.name')} hint={t('snap.nameHint')}>
        <Input mono autoFocus value={name} placeholder="before-upgrade" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && take.mutate()} />
      </Field>
    </Modal>
  )
}
