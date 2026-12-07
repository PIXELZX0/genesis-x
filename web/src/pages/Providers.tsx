import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Plus, Trash2, Wrench } from 'lucide-react'
import { useState } from 'react'
import { api, del, post, type Provider } from '../api'
import { Choice } from '../components/Choice'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'

const KIND_LABEL: Record<string, string> = { anthropic: 'Anthropic', openai_compat: 'OpenAI-compatible', echo: 'Echo (offline test)' }

export default function Providers() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [adding, setAdding] = useState(false)
  const [tests, setTests] = useState<Record<string, string>>({})
  const list = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`) })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/providers/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['providers', org.id] }) })
  async function test(id: string) {
    setTests((t) => ({ ...t, [id]: 'testing…' }))
    try {
      const r = await post<{ ok: boolean; error?: string; latency_ms?: number; models?: string[] }>(`/api/providers/${id}/test`)
      setTests((t) => ({ ...t, [id]: r.ok ? `ok · ${r.latency_ms} ms${r.models?.length ? ` · ${r.models.length} models` : ''}` : `failed: ${r.error}` }))
    } catch (e) {
      setTests((t) => ({ ...t, [id]: `failed: ${(e as Error).message}` }))
    }
  }

  return (
    <Page>
      <PageHeader
        title="Providers"
        subtitle="Model credentials for this organization. Keys are encrypted at rest; each agent picks one."
        actions={
          isAdmin && (
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setAdding(true)}>
              Add provider
            </Button>
          )
        }
      />
      <ErrorText error={remove.error} />
      <Panel className="mt-6">
        {list.data?.length === 0 ? (
          <Empty icon={<Wrench size={26} />} title="No providers yet">
            Add an Anthropic API key or an OpenAI-compatible endpoint (vLLM, Ollama, …). Agents cannot run without one.
          </Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[200px]">Name</Th>
                <Th className="w-[170px]">Kind</Th>
                <Th>Models</Th>
                <Th className="w-[90px]">Key</Th>
                <Th className="w-[70px]">Agents</Th>
                <Th className="w-[220px]" />
              </tr>
            </thead>
            <tbody>
              {list.data?.map((p) => (
                <tr key={p.id}>
                  <Td className="h-[56px]">
                    <div className="truncate">{p.name}</div>
                    {p.base_url && <div className="truncate font-mono text-[11.5px] text-fg-3">{p.base_url}</div>}
                  </Td>
                  <Td className="text-fg-2">{KIND_LABEL[p.kind]}</Td>
                  <Td>
                    <span className="flex flex-wrap gap-1">
                      {p.models.slice(0, 2).map((m) => (
                        <Tag key={m}>{m}</Tag>
                      ))}
                      {p.models.length > 2 && <Tag>+{p.models.length - 2}</Tag>}
                    </span>
                  </Td>
                  <Td className="font-mono text-[12px] text-fg-3">{p.key_hint ?? '—'}</Td>
                  <Td className="font-mono text-[12.5px]">{p.agent_count}</Td>
                  <Td>
                    {isAdmin && (
                      <span className="flex items-center justify-end gap-2">
                        {tests[p.id] && <span className={`truncate font-mono text-[11.5px] ${tests[p.id].startsWith('ok') ? 'text-ok' : tests[p.id].startsWith('failed') ? 'text-err' : 'text-fg-3'}`} title={tests[p.id]}>{tests[p.id]}</span>}
                        <Button size="sm" onClick={() => test(p.id)}>
                          Test
                        </Button>
                        <button className="cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(`Delete ${p.name}? Agents using it stop working until you pick another.`) && remove.mutate(p.id)}>
                          <Trash2 size={15} />
                        </button>
                      </span>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      {adding && <AddProvider onClose={() => setAdding(false)} />}
    </Page>
  )
}

function AddProvider({ onClose }: { onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [kind, setKind] = useState<Provider['kind']>('anthropic')
  const [f, setF] = useState({ name: '', base_url: '', api_key: '', models: '' })
  const add = useMutation({
    mutationFn: () =>
      post(`/api/orgs/${org.id}/providers`, {
        kind,
        name: f.name || KIND_LABEL[kind],
        base_url: f.base_url || null,
        api_key: f.api_key || null,
        models: f.models.split(/[\s,]+/).filter(Boolean),
      }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['providers', org.id] })
      onClose()
    },
  })
  return (
    <Modal
      title="Add provider"
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={add.isPending} onClick={() => add.mutate()}>
            Add provider
          </Button>
        </>
      }
    >
      <div className="flex gap-3">
        <Choice title="Anthropic" sub="Claude models" active={kind === 'anthropic'} onClick={() => setKind('anthropic')} />
        <Choice title="OpenAI-compatible" sub="vLLM · Ollama · others" active={kind === 'openai_compat'} onClick={() => setKind('openai_compat')} />
        <Choice title="Echo" sub="offline testing" active={kind === 'echo'} onClick={() => setKind('echo')} />
      </div>
      <Field label="Name">
        <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder={kind === 'anthropic' ? 'Anthropic · prod' : kind === 'echo' ? 'Echo' : 'Local vLLM'} />
      </Field>
      {kind !== 'echo' && (
        <>
          <Field label={kind === 'anthropic' ? 'Base URL (optional)' : 'Base URL'} hint={kind === 'anthropic' ? 'Leave empty for api.anthropic.com.' : 'Up to /v1, e.g. http://gpu-box:8000/v1'}>
            <Input mono value={f.base_url} onChange={(e) => setF({ ...f, base_url: e.target.value })} placeholder={kind === 'anthropic' ? 'https://api.anthropic.com' : 'http://localhost:11434/v1'} />
          </Field>
          <Field label={kind === 'anthropic' ? 'API key' : 'API key (optional)'}>
            <Input mono type="password" value={f.api_key} onChange={(e) => setF({ ...f, api_key: e.target.value })} placeholder={kind === 'anthropic' ? 'sk-ant-…' : ''} autoComplete="off" />
          </Field>
        </>
      )}
      {kind === 'echo' && <p className="text-[13px] text-fg-2">Echo needs no key. Messages starting with <code className="font-mono">run: </code> become a bash tool call, so you can test VMs and tools without a model.</p>}
      <Field label="Models" hint={kind === 'anthropic' ? 'Leave empty for claude-opus-5-5, claude-sonnet-5-5 and claude-haiku-5-5.' : 'Comma separated. Agents can also type any model id.'}>
        <Input mono value={f.models} onChange={(e) => setF({ ...f, models: e.target.value })} placeholder={kind === 'openai_compat' ? 'qwen3-coder, llama-3.3-70b' : ''} />
      </Field>
      <ErrorText error={add.error} />
    </Modal>
  )
}
