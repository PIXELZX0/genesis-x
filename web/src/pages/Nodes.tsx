import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { HardDrive, Pencil, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, type NodeInfo } from '../api'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Button, Copyable, Empty, ErrorText, Field, Input, Meter, Modal, PageHeader, Panel, Status, Tag, Td, Th, Table } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, mem } from '../format'
import { t, tr } from '../i18n'

export default function Nodes() {
  const { me } = useOrg()
  const qc = useQueryClient()
  const [adding, setAdding] = useState(false)
  const [renaming, setRenaming] = useState<NodeInfo | null>(null)
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), refetchInterval: 5000, enabled: me.is_superadmin })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/nodes/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['nodes'] }) })
  if (!me.is_superadmin) return <Page><Empty title={t('common.adminsOnly')}>{t('nodes.adminsOnlyBody')}</Empty></Page>

  return (
    <Page>
      <PageHeader
        title={t('nav.nodes')}
        subtitle={t('nodes.subtitle')}
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setAdding(true)}>
            {t('nodes.add')}
          </Button>
        }
      />
      <ErrorText error={remove.error} />
      <Panel className="mt-6">
        {nodes.data?.length === 0 ? (
          <Empty icon={<HardDrive size={28} />} title={t('nodes.none')}>{t('nodes.noneBody')}</Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('col.node')}</Th>
                <Th className="w-[100px]">{t('col.status')}</Th>
                <Th className="w-[100px]">{t('common.provider')}</Th>
                <Th className="w-[170px]">{t('col.cpu')}</Th>
                <Th className="w-[170px]">{t('col.memory')}</Th>
                <Th className="w-[100px]">{t('col.vms')}</Th>
                <Th className="w-[90px]">{t('col.seen')}</Th>
                <Th className="w-[70px]" />
              </tr>
            </thead>
            <tbody>
              {nodes.data?.map((n) => {
                const cpu = n.capacity.cpus ? n.used.cpus / n.capacity.cpus : 0
                const m = n.capacity.memory_mb ? n.used.memory_mb / n.capacity.memory_mb : 0
                return (
                  <tr key={n.id}>
                    <Td className="h-[58px]">
                      <div className="font-mono text-[13.5px]">{n.name}</div>
                      {n.host_computer && <div className="truncate font-mono text-[11px] text-fg-3">{t('nodes.hostComputer', { name: n.host_computer.name })}</div>}
                      <div className="flex gap-1 pt-0.5">
                        {n.version && <span className="font-mono text-[11px] text-fg-3">v{n.version}</span>}
                        {Object.entries(n.labels).map(([k, v]) => (
                          <Tag key={k} className="h-[18px] text-[10.5px]">
                            {k}={v}
                          </Tag>
                        ))}
                      </div>
                    </Td>
                    <Td>
                      <Status status={n.status} />
                    </Td>
                    <Td className="font-mono text-[12.5px] text-fg-2">{n.provider ?? '—'}</Td>
                    <Td>
                      <div className="mb-1 font-mono text-[11.5px] text-fg-2">
                        {n.used.cpus.toFixed(1)} / {n.capacity.cpus ?? '?'} vCPU
                      </div>
                      <Meter value={cpu} />
                    </Td>
                    <Td>
                      <div className="mb-1 font-mono text-[11.5px] text-fg-2">
                        {mem(n.used.memory_mb)} / {mem(n.capacity.memory_mb ?? 0)}
                      </div>
                      <Meter value={m} />
                    </Td>
                    <Td className="font-mono text-[12.5px]">{n.vm_count}</Td>
                    <Td className="font-mono text-[12px] text-fg-3">{n.last_seen_at ? t('time.ago', { t: ago(n.last_seen_at) }) : t('time.never')}</Td>
                    <Td>
                      <div className="flex items-center justify-end gap-3">
                        <button title={t('nodes.rename')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => setRenaming(n)}>
                          <Pencil size={15} />
                        </button>
                        <button title={t('nodes.remove')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('nodes.removeConfirm', { name: n.name }), t('nodes.remove'))) && remove.mutate(n.id)}>
                          <Trash2 size={15} />
                        </button>
                      </div>
                    </Td>
                  </tr>
                )
              })}
            </tbody>
          </Table>
        )}
      </Panel>
      {adding && <AddNode onClose={() => setAdding(false)} />}
      {renaming && <RenameNode node={renaming} onClose={() => setRenaming(null)} />}
    </Page>
  )
}

function RenameNode({ node, onClose }: { node: NodeInfo; onClose: () => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState(node.name)
  const save = useMutation({
    mutationFn: () => patch(`/api/nodes/${node.id}`, { name: name.trim() }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['nodes'] })
      qc.invalidateQueries({ queryKey: ['vms'] })
      onClose()
    },
  })
  const changed = name.trim() !== '' && name.trim() !== node.name
  return (
    <Modal
      title={t('nodes.rename')}
      subtitle={[node.name, node.provider, tr('nodes.computers', node.vm_count === 1 ? 'one' : 'other', { n: node.vm_count })].filter(Boolean).join(' · ')}
      onClose={onClose}
      width={440}
      footer={
        <>
          <ErrorText error={save.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!changed || save.isPending} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <Field label={t('common.name')} hint={t('nodes.renameHint')}>
        <Input mono autoFocus value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && changed && save.mutate()} />
      </Field>
    </Modal>
  )
}

function AddNode({ onClose }: { onClose: () => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const create = useMutation({
    mutationFn: () => post<{ token: string; command: string; docker_command: string; install_command: string }>('/api/nodes', { name }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['nodes'] }),
  })
  return (
    <Modal
      title={t('nodes.add')}
      subtitle={t('nodes.addSubtitle')}
      onClose={onClose}
      width={680}
      footer={
        create.data ? (
          <Button variant="primary" onClick={onClose}>
            {t('common.done')}
          </Button>
        ) : (
          <>
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
              {t('nodes.createToken')}
            </Button>
          </>
        )
      }
    >
      {!create.data ? (
        <>
          <Field label={t('common.name')}>
            <Input mono value={name} onChange={(e) => setName(e.target.value)} placeholder="seoul-a1" autoFocus />
          </Field>
          <ErrorText error={create.error} />
        </>
      ) : (
        <>
          <p className="text-[13px] text-fg-2">{t('nodes.runOne')}</p>
          <Field group label={t('nodes.asScript')} hint={t('nodes.asScriptHint')}>
            <Copyable value={create.data.install_command} />
          </Field>
          <Field group label={t('nodes.asContainer')} hint={t('nodes.asContainerHint')}>
            <Copyable value={create.data.docker_command} />
          </Field>
          <Field group label={t('nodes.asBinary')}>
            <Copyable value={create.data.command} />
          </Field>
          <p className="text-[12.5px] text-fg-3">{t('nodes.appears')}</p>
        </>
      )}
    </Modal>
  )
}
