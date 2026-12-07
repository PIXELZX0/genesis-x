import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRound, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, post, type ApiKey } from '../api'
import { Choice } from '../components/Choice'
import { Page } from '../components/Page'
import { Button, Copyable, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Select, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, clock } from '../format'

const SCOPES = { '*': 'Full access', run: 'Run agents', read: 'Read only' } as Record<string, string>

export default function ApiKeys() {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [creating, setCreating] = useState(false)
  const keys = useQuery({ queryKey: ['keys', org.id], queryFn: () => api<ApiKey[]>(`/api/orgs/${org.id}/keys`) })
  const revoke = useMutation({ mutationFn: (id: string) => del(`/api/keys/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['keys', org.id] }) })

  return (
    <Page>
      <PageHeader
        title="API Keys"
        subtitle="Call agents from your own code: POST /api/agents/{id}/tasks with Authorization: Bearer <key>."
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setCreating(true)}>
            New key
          </Button>
        }
      />
      <ErrorText error={revoke.error} />
      <Panel className="mt-6">
        {keys.data?.length === 0 ? (
          <Empty icon={<KeyRound size={26} />} title="No API keys">Keys act as you, limited to this organization and the scope you choose.</Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>Name</Th>
                <Th className="w-[150px]">Key</Th>
                <Th className="w-[120px]">Scope</Th>
                <Th className="w-[120px]">Owner</Th>
                <Th className="w-[100px]">Created</Th>
                <Th className="w-[100px]">Last used</Th>
                <Th className="w-[50px]" />
              </tr>
            </thead>
            <tbody>
              {keys.data?.map((k) => (
                <tr key={k.id}>
                  <Td className="truncate">
                    {k.name}
                    {k.expires_at && <span className="ml-2 font-mono text-[11px] text-fg-3">expires {clock(k.expires_at)}</span>}
                  </Td>
                  <Td className="font-mono text-[12.5px] text-fg-2">{k.prefix}…</Td>
                  <Td>
                    {k.scopes.map((s) => (
                      <Tag key={s}>{SCOPES[s] ?? s}</Tag>
                    ))}
                  </Td>
                  <Td className="truncate text-fg-2">{k.owner}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{clock(k.created_at)}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{k.last_used_at ? `${ago(k.last_used_at)} ago` : 'never'}</Td>
                  <Td>
                    <button title="Revoke" className="cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(`Revoke ${k.name}? Apps using it stop working.`) && revoke.mutate(k.id)}>
                      <Trash2 size={15} />
                    </button>
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {creating && <NewKey onClose={() => setCreating(false)} />}
    </Page>
  )
}

function NewKey({ onClose }: { onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const [scope, setScope] = useState('run')
  const [expires, setExpires] = useState('90')
  const create = useMutation({
    mutationFn: () => post<{ key: string }>(`/api/orgs/${org.id}/keys`, { name, scopes: [scope], expires_in_days: expires ? +expires : null }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['keys', org.id] }),
  })
  const base = location.origin
  return (
    <Modal
      title={create.data ? 'Copy your key' : 'New API key'}
      subtitle={create.data ? 'It is shown only once.' : undefined}
      onClose={onClose}
      width={580}
      footer={
        create.data ? (
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
              Create key
            </Button>
          </>
        )
      }
    >
      {!create.data ? (
        <>
          <Field label="Name">
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="ci-pipeline" autoFocus />
          </Field>
          <Field label="Scope">
            <div className="flex gap-3">
              <Choice title="Run agents" sub="read + tasks + messages" active={scope === 'run'} onClick={() => setScope('run')} />
              <Choice title="Read only" sub="GET requests" active={scope === 'read'} onClick={() => setScope('read')} />
              <Choice title="Full access" sub="everything you can do" active={scope === '*'} onClick={() => setScope('*')} />
            </div>
          </Field>
          <Field label="Expires">
            <Select value={expires} onChange={(e) => setExpires(e.target.value)}>
              <option value="30">In 30 days</option>
              <option value="90">In 90 days</option>
              <option value="365">In a year</option>
              <option value="">Never</option>
            </Select>
          </Field>
          <ErrorText error={create.error} />
        </>
      ) : (
        <>
          <Copyable value={create.data.key} />
          <Field label="Start a task">
            <Copyable value={`curl -X POST ${base}/api/agents/AGENT_ID/tasks -H 'Authorization: Bearer ${create.data.key}' -H 'content-type: application/json' -d '{"prompt":"Summarize yesterday’s errors"}'`} />
          </Field>
          <Field label="Get the result">
            <Copyable value={`curl ${base}/api/sessions/SESSION_ID -H 'Authorization: Bearer ${create.data.key}'`} />
          </Field>
        </>
      )}
    </Modal>
  )
}
