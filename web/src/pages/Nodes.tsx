import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { HardDrive, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, post, type NodeInfo } from '../api'
import { Page } from '../components/Page'
import { Button, Copyable, Empty, ErrorText, Field, Input, Meter, Modal, PageHeader, Panel, Status, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, mem } from '../format'

export default function Nodes() {
  const { me } = useOrg()
  const qc = useQueryClient()
  const [adding, setAdding] = useState(false)
  const nodes = useQuery({ queryKey: ['nodes'], queryFn: () => api<NodeInfo[]>('/api/nodes'), refetchInterval: 5000, enabled: me.is_superadmin })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/nodes/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['nodes'] }) })
  if (!me.is_superadmin) return <Page><Empty title="Administrators only">Nodes are managed by system administrators.</Empty></Page>

  return (
    <Page>
      <PageHeader
        title="Nodes"
        subtitle="Hosts that run VMs. Each node runs gx-node and connects out to this server."
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setAdding(true)}>
            Add node
          </Button>
        }
      />
      <ErrorText error={remove.error} />
      <Panel className="mt-6">
        {nodes.data?.length === 0 ? (
          <Empty icon={<HardDrive size={28} />} title="No nodes yet">Add a node to start creating VMs. Any Linux host with Docker or Podman works.</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>Node</Th>
                <Th className="w-[100px]">Status</Th>
                <Th className="w-[100px]">Provider</Th>
                <Th className="w-[170px]">CPU</Th>
                <Th className="w-[170px]">Memory</Th>
                <Th className="w-[70px]">VMs</Th>
                <Th className="w-[90px]">Seen</Th>
                <Th className="w-[50px]" />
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
                    <Td className="font-mono text-[12px] text-fg-3">{n.last_seen_at ? `${ago(n.last_seen_at)} ago` : 'never'}</Td>
                    <Td>
                      <button title="Remove node" className="cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(`Remove node ${n.name}?`) && remove.mutate(n.id)}>
                        <Trash2 size={15} />
                      </button>
                    </Td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        )}
      </Panel>
      {adding && <AddNode onClose={() => setAdding(false)} />}
    </Page>
  )
}

function AddNode({ onClose }: { onClose: () => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const create = useMutation({
    mutationFn: () => post<{ token: string; command: string; docker_command: string }>('/api/nodes', { name }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['nodes'] }),
  })
  return (
    <Modal
      title="Add node"
      subtitle="The node dials out to this server, so it can sit behind NAT."
      onClose={onClose}
      width={600}
      footer={
        create.data ? (
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
              Create join token
            </Button>
          </>
        )
      }
    >
      {!create.data ? (
        <>
          <Field label="Name">
            <Input mono value={name} onChange={(e) => setName(e.target.value)} placeholder="seoul-a1" autoFocus />
          </Field>
          <ErrorText error={create.error} />
        </>
      ) : (
        <>
          <p className="text-[13px] text-fg-2">Run one of these on a host with Docker. VM images are pulled from GHCR automatically. The token is shown only once.</p>
          <Field label="Run the node as a container" hint="The server URL must be reachable from inside the container (not localhost).">
            <Copyable value={create.data.docker_command} />
          </Field>
          <Field label="Or run the gx-node binary">
            <Copyable value={create.data.command} />
          </Field>
          <p className="text-[12.5px] text-fg-3">The node appears as online within a few seconds.</p>
        </>
      )}
    </Modal>
  )
}
