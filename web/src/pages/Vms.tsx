import { useQuery } from '@tanstack/react-query'
import { Plus, Server, SquareTerminal } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, type Vm } from '../api'
import { shortImage } from '../components/Choice'
import { NewVmModal } from '../components/NewVm'
import { Page } from '../components/Page'
import { Button, Empty, PageHeader, Panel, SearchBox, Segmented, Status, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { mem } from '../format'

export default function Vms() {
  const { org, me } = useOrg()
  const nav = useNavigate()
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState('all')
  const [modal, setModal] = useState(false)
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => api<Vm[]>(`/api/orgs/${org.id}/vms`), refetchInterval: 5000 })
  const rows = (vms.data ?? []).filter((v) => (filter === 'all' || v.status === filter) && v.name.toLowerCase().includes(q.toLowerCase()))

  return (
    <Page>
      <PageHeader
        title="VMs"
        subtitle="Isolated machines where agent tools run. Unlimited, placed across nodes."
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setModal(true)}>
            New VM
          </Button>
        }
      />
      <div className="mt-6 flex items-center justify-between">
        <SearchBox value={q} onChange={setQ} placeholder="Search VMs" className="w-[260px]" />
        <Segmented
          value={filter}
          onChange={setFilter}
          options={[
            { id: 'all', label: 'All' },
            { id: 'running', label: 'Running' },
            { id: 'stopped', label: 'Stopped' },
            { id: 'error', label: 'Error' },
          ]}
        />
      </div>
      <Panel className="mt-6">
        {vms.data && rows.length === 0 ? (
          <Empty icon={<Server size={28} />} title={vms.data.length ? 'No VMs match' : 'No VMs yet'}>
            {vms.data.length ? 'Try another filter.' : 'Create a VM, then attach it to an agent so it has somewhere to run tools.'}
          </Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>Name</Th>
                <Th className="w-[110px]">Status</Th>
                <Th className="w-[130px]">Node</Th>
                <Th className="w-[150px]">Spec</Th>
                <Th className="w-[170px]">Agents</Th>
                <Th className="w-[120px]">Created by</Th>
                <Th className="w-[50px]" />
              </tr>
            </thead>
            <tbody>
              {rows.map((v) => (
                <tr key={v.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/vms/${v.id}`)}>
                  <Td className="h-[56px]">
                    <div className="truncate font-mono text-[13.5px]">{v.name}</div>
                    <div className="truncate font-mono text-[11.5px] text-fg-3">{shortImage(v.image, me.default_image)}</div>
                  </Td>
                  <Td>
                    <Status status={v.status} />
                  </Td>
                  <Td className="truncate font-mono text-[12.5px] text-fg-2">{v.node_name ?? '—'}</Td>
                  <Td className="font-mono text-[12.5px] whitespace-nowrap text-fg-2">
                    {v.cpus} vCPU · {mem(v.memory_mb)}
                  </Td>
                  <Td className="truncate text-fg-2">
                    {v.agents[0]?.name ?? <span className="text-fg-3">—</span>}
                    {v.agents.length > 1 && <span className="ml-1 font-mono text-[12px] text-fg-3">+{v.agents.length - 1}</span>}
                  </Td>
                  <Td className="truncate text-fg-2">{v.created_by_agent ? <Tag>agent</Tag> : v.created_by_name}</Td>
                  <Td>
                    <button title="Open terminal" className="cursor-pointer text-fg-3 hover:text-fg" onClick={(e) => (e.stopPropagation(), nav(`/vms/${v.id}?tab=terminal`))}>
                      <SquareTerminal size={15} />
                    </button>
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {modal && <NewVmModal onClose={() => setModal(false)} />}
    </Page>
  )
}
