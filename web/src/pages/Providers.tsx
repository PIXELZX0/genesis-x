import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Copy, Plus, Trash2, Wrench } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { api, del, post, type Provider } from '../api'
import { Choice } from '../components/Choice'
import { Page } from '../components/Page'
import { Button, Dot, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Tag, Td, Textarea, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { KIND, KINDS, kindLabel, type ProviderKind } from '../providers'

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
            Add an API key (Anthropic, Gemini, gateways), cloud credentials (Vertex AI, Bedrock), a ChatGPT sign-in or an OpenAI-compatible endpoint. Agents cannot run without one.
          </Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th className="w-[200px]">Name</Th>
                <Th className="w-[170px]">Kind</Th>
                <Th>Models</Th>
                <Th className="w-[160px]">Key</Th>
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
                  <Td className="text-fg-2">
                    <div className="truncate">{kindLabel(p.kind)}</div>
                    {p.region && <div className="truncate font-mono text-[11.5px] text-fg-3">{p.region}</div>}
                  </Td>
                  <Td>
                    <span className="flex min-w-0 flex-wrap gap-1">
                      {p.models.slice(0, 2).map((m) => (
                        <Tag key={m} className="max-w-full truncate">
                          {m}
                        </Tag>
                      ))}
                      {p.models.length > 2 && <Tag>+{p.models.length - 2}</Tag>}
                    </span>
                  </Td>
                  <Td className="font-mono text-[12px] text-fg-3">
                    <div className="truncate" title={p.key_hint ?? undefined}>
                      {p.key_hint ?? '—'}
                    </div>
                  </Td>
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
  const [kind, setKind] = useState<ProviderKind>('anthropic')
  const [f, setF] = useState({ name: '', base_url: '', region: '', api_key: '', models: '' })
  const [customBase, setCustomBase] = useState(false)
  const [pasteTokens, setPasteTokens] = useState(false)
  const info = KIND[kind]
  const name = f.name.trim() || info.label
  const models = f.models.split(/[\s,]+/).filter(Boolean)
  const done = () => {
    qc.invalidateQueries({ queryKey: ['providers', org.id] })
    onClose()
  }
  const add = useMutation({
    mutationFn: () =>
      post(`/api/orgs/${org.id}/providers`, {
        kind,
        name,
        base_url: f.base_url || null,
        region: f.region || null,
        api_key: f.api_key || null,
        models,
      }),
    onSuccess: done,
  })
  const signIn = useChatgptSignIn(org.id, { name, models }, done)
  const deviceFlow = kind === 'chatgpt_codex' && !pasteTokens
  const pick = (k: ProviderKind) => {
    setKind(k)
    setCustomBase(false)
    setPasteTokens(false)
    signIn.reset()
    add.reset()
  }
  const secret = info.secret
  return (
    <Modal
      title="Add provider"
      subtitle="Keys and tokens are encrypted at rest. Agents pick one provider."
      onClose={onClose}
      width={600}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          {deviceFlow ? (
            <Button variant="primary" disabled={signIn.busy} onClick={signIn.start}>
              {signIn.code ? 'Waiting for ChatGPT…' : signIn.busy ? 'Starting…' : 'Sign in with ChatGPT'}
            </Button>
          ) : (
            <Button variant="primary" disabled={add.isPending} onClick={() => add.mutate()}>
              {add.isPending ? 'Adding…' : 'Add provider'}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-2">
        <span className="text-[13px] text-fg-2">Provider</span>
        <div className="grid grid-cols-3 gap-2">
          {KINDS.map((k) => (
            <Choice key={k.id} title={k.label} sub={k.sub} active={kind === k.id} onClick={() => pick(k.id)} />
          ))}
        </div>
      </div>
      <div className="flex gap-4">
        <Field label="Name" className="flex-1">
          <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder={info.name} />
        </Field>
        {info.region && (
          <Field label="Region" className="flex-1">
            <Input mono value={f.region} onChange={(e) => setF({ ...f, region: e.target.value })} placeholder={info.region.placeholder} />
          </Field>
        )}
      </div>
      {info.region && <p className="-mt-2 text-[12px] text-fg-3">{info.region.hint}</p>}
      {kind === 'openai_compat' && (
        <Field label="Base URL" hint="Up to /v1, e.g. http://gpu-box:8000/v1">
          <Input mono value={f.base_url} onChange={(e) => setF({ ...f, base_url: e.target.value })} placeholder="http://localhost:11434/v1" />
        </Field>
      )}
      {deviceFlow ? (
        <>
          {signIn.code && (
            <div className="flex flex-col gap-3 rounded-ui border border-line bg-bg p-4">
              <span className="text-[13px] text-fg-2">
                Open{' '}
                <a className="text-fg underline underline-offset-4" href={signIn.code.verification_url} target="_blank" rel="noreferrer">
                  {signIn.code.verification_url.replace(/^https:\/\//, '')}
                </a>{' '}
                and enter this code
              </span>
              <span className="flex items-center gap-3">
                <span className="font-mono text-[22px] font-medium tracking-[0.12em]">{signIn.code.user_code}</span>
                <button type="button" title="Copy code" className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => navigator.clipboard?.writeText(signIn.code!.user_code)}>
                  <Copy size={15} />
                </button>
              </span>
              <span className="flex items-center gap-1.5 text-[12px] text-fg-3">
                <Dot status="pending" /> Waiting for sign-in… the code expires in 15 minutes
              </span>
            </div>
          )}
          {!signIn.code && <p className="text-[13px] text-fg-2">Sign in with a ChatGPT account. Agents then use the models of its plan through the Codex backend.</p>}
          <button type="button" className="cursor-pointer self-start text-[12.5px] text-fg-2 underline underline-offset-4 hover:text-fg" onClick={() => (signIn.reset(), setPasteTokens(true))}>
            Or paste the tokens from ~/.codex/auth.json instead
          </button>
          <ErrorText error={signIn.error} />
        </>
      ) : (
        secret && (
          <Field label={secret.optional ? `${secret.label} (optional)` : secret.label} hint={secret.hint}>
            {secret.multiline ? (
              <Textarea className="font-mono text-[12.5px]" value={f.api_key} onChange={(e) => setF({ ...f, api_key: e.target.value })} placeholder={secret.placeholder} spellCheck={false} />
            ) : (
              <Input mono type="password" value={f.api_key} onChange={(e) => setF({ ...f, api_key: e.target.value })} placeholder={secret.placeholder} autoComplete="off" />
            )}
          </Field>
        )
      )}
      {kind === 'echo' && <p className="text-[13px] text-fg-2">Echo needs no key. Messages starting with <code className="font-mono">run: </code> become a bash tool call, so you can test VMs and tools without a model.</p>}
      {kind !== 'echo' && (
        <Field label="Models" hint={info.models.hint}>
          <Input mono value={f.models} onChange={(e) => setF({ ...f, models: e.target.value })} placeholder={info.models.placeholder} />
        </Field>
      )}
      {info.base &&
        (customBase ? (
          <Field label="Base URL (optional)" hint={`Leave empty for ${info.base}.`}>
            <Input mono value={f.base_url} onChange={(e) => setF({ ...f, base_url: e.target.value })} placeholder={info.base} />
          </Field>
        ) : (
          <button type="button" className="cursor-pointer self-start text-[12.5px] text-fg-3 hover:text-fg" onClick={() => setCustomBase(true)}>
            Custom endpoint…
          </button>
        ))}
      {!deviceFlow && <ErrorText error={add.error} />}
    </Modal>
  )
}

interface DeviceCode {
  device_auth_id: string
  user_code: string
  interval: number
  verification_url: string
}

/** ChatGPT device-code sign-in: start, then poll until the server has created the provider. */
function useChatgptSignIn(orgId: string, body: { name: string; models: string[] }, onDone: () => void) {
  const [code, setCode] = useState<DeviceCode | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const latest = useRef({ body, onDone })
  latest.current = { body, onDone }
  useEffect(() => {
    if (!code) return
    let stopped = false
    let timer: ReturnType<typeof setTimeout>
    const deadline = Date.now() + 15 * 60_000
    const tick = async () => {
      if (stopped) return
      if (Date.now() > deadline) {
        setCode(null)
        setBusy(false)
        setError(new Error('The code expired. Start the sign-in again.'))
        return
      }
      try {
        const r = await post<{ status: 'pending' | 'done' }>(`/api/orgs/${orgId}/providers/chatgpt/device/poll`, {
          device_auth_id: code.device_auth_id,
          user_code: code.user_code,
          ...latest.current.body,
        })
        if (stopped) return
        if (r.status === 'done') {
          latest.current.onDone()
          return
        }
        timer = setTimeout(tick, Math.max(code.interval, 3) * 1000)
      } catch (e) {
        if (stopped) return
        setCode(null)
        setBusy(false)
        setError(e)
      }
    }
    timer = setTimeout(tick, Math.max(code.interval, 3) * 1000)
    return () => {
      stopped = true
      clearTimeout(timer)
    }
  }, [code, orgId])
  return {
    code,
    busy,
    error,
    start: async () => {
      setBusy(true)
      setError(null)
      try {
        setCode(await post<DeviceCode>(`/api/orgs/${orgId}/providers/chatgpt/device`))
      } catch (e) {
        setBusy(false)
        setError(e)
      }
    },
    reset: () => {
      setCode(null)
      setBusy(false)
      setError(null)
    },
  }
}
