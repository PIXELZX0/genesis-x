import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CircleX, ExternalLink, Globe, KeyRound, KeySquare, PlugZap, RefreshCw, Trash2 } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { api, del, post, type Agent, type McpProbe, type McpServer } from '../api'
import { t, tr } from '../i18n'
import { Button, Copyable, Empty, ErrorText, Field, Input, Modal, Panel, Segmented, Tag, Textarea, cx } from './ui'

type Form = { name: string; transport: 'stdio' | 'http'; command: string; args: string; url: string; env: string }
const EMPTY: Form = { name: '', transport: 'stdio', command: '', args: '', url: '', env: '' }

/** `KEY=value` (an environment) or `Name: value` (HTTP headers) lines as an object. */
function pairs(text: string, http: boolean) {
  return Object.fromEntries(
    text
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l.includes(http ? ':' : '='))
      .map((l) => {
        const i = l.indexOf(http ? ':' : '=')
        return [l.slice(0, i).trim(), l.slice(i + 1).trim()]
      }),
  )
}

/** A sign-in window and the message it posts when it ends (see api/mcp.rs `page`). */
function useSignInWindow(onEnd: (ok: boolean, message: string) => void) {
  const win = useRef<Window | null>(null)
  const end = useRef(onEnd)
  end.current = onEnd
  useEffect(() => {
    const onMsg = (e: MessageEvent) => {
      if (e.source !== win.current || e.data?.type !== 'gx-mcp-oauth') return
      end.current(!!e.data.ok, String(e.data.message ?? ''))
    }
    window.addEventListener('message', onMsg)
    // Closed without a message: the list may still have changed.
    const timer = setInterval(() => {
      if (win.current?.closed) {
        win.current = null
        end.current(false, '')
      }
    }, 800)
    return () => {
      window.removeEventListener('message', onMsg)
      clearInterval(timer)
    }
  }, [])
  /** Open the window now (inside the click, so it is not blocked), then point it at `url()`. */
  return async (url: () => Promise<string>) => {
    const w = window.open('', 'gx-mcp-oauth', 'popup,width=560,height=720')
    win.current = w
    try {
      const u = await url()
      if (w) w.location.href = u
      else window.location.href = u
    } catch (e) {
      w?.close()
      win.current = null
      throw e
    }
  }
}

function AuthLine({ m }: { m: McpServer }) {
  const auth = m.auth ?? (m.has_env ? (m.transport === 'http' ? 'headers' : 'env') : 'none')
  const Icon = auth === 'oauth' ? KeyRound : auth === 'none' ? Globe : KeySquare
  const label =
    auth === 'oauth' ? t('mcp.auth.oauthAt', { issuer: m.oauth_issuer ?? '' }) : auth === 'headers' ? t('mcp.auth.headers') : auth === 'env' ? t('mcp.auth.env') : t('mcp.auth.none')
  return (
    <span className="inline-flex items-center gap-1.5 font-mono text-[11.5px] text-fg-2">
      <Icon size={12} className="text-fg-3" />
      {label}
    </span>
  )
}

/** What a check found, a name and a value a line. */
function Facts({ lines }: { lines: [string, string][] }) {
  return lines.map(([k, v]) => (
    <div key={k} className="flex items-center gap-2 text-[12px]">
      <span className="w-[92px] shrink-0 text-fg-3">{k}</span>
      <span className="min-w-0 truncate font-mono text-fg">{v}</span>
    </div>
  ))
}

/** Why a server could not be reached, or did not answer as an MCP server. */
function Failed({ p }: { p: McpProbe }) {
  return (
    <div className="flex flex-col gap-2 rounded-ui border border-line-strong bg-sunken p-3">
      <div className="flex items-center gap-2 text-[13px] font-semibold">
        <CircleX size={14} className="text-err" />
        {t('mcp.test.failed')}
      </div>
      {p.error && <p className="text-[12px] leading-[1.45] text-fg-2">{p.error}</p>}
      {p.computer && <Facts lines={[[t('mcp.test.computer'), p.computer]]} />}
    </div>
  )
}

/** A way to sign in to an HTTP server: OAuth, or what is sent in its headers. */
type Method = 'oauth' | 'bearer' | 'basic' | 'headers'

/** How a server that refused wants to be signed in to; null when it failed for another reason. */
function methodFor(p: McpProbe): Method | null {
  if (p.ok) return null
  if (p.auth === 'oauth' && p.oauth) return 'oauth'
  if (p.auth === 'bearer' || p.auth === 'basic') return p.auth
  return p.status === 401 || p.status === 403 ? 'bearer' : null
}

type OAuthClient = { scope: string; client_id: string | null; client_secret: string | null }

/**
 * Signs in to an HTTP server that is being added, the way the check found it wants (`start`), or
 * another way the person picks: many servers with OAuth take a token made on their site as well.
 */
function SignIn({ name, start, found, onHeaders, onAddAnyway, onOAuth, oauthPending, oauthError, onClose }: {
  name: string
  start: Method
  /** The check without a sign-in, when there was one. */
  found: McpProbe | null
  /** Checks the server with these headers, and adds it when it answers. */
  onHeaders: (headers: Record<string, string>) => Promise<McpProbe>
  onAddAnyway: (headers: Record<string, string>) => Promise<unknown>
  onOAuth: (client: OAuthClient) => void
  oauthPending: boolean
  oauthError: unknown
  onClose: () => void
}) {
  const form = useId()
  const [method, setMethod] = useState(start)
  const [s, setS] = useState({ token: '', user: '', password: '', headers: '' })
  const [scope, setScope] = useState<string | null>(null)
  const [client, setClient] = useState({ id: '', secret: '' })
  // What the server said it wants: at the first check, or to a token given without one.
  const [asks, setAsks] = useState(found && methodFor(found) ? found : null)
  const headers = (): Record<string, string> => {
    if (method === 'headers') return pairs(s.headers, true)
    if (method === 'basic') return { Authorization: `Basic ${base64(`${s.user}:${s.password}`)}` }
    return { Authorization: `Bearer ${s.token.trim().replace(/^bearer\s+/i, '')}` }
  }
  const connect = useMutation({
    mutationFn: async () => {
      const p = await onHeaders(headers())
      if (!asks && methodFor(p)) setAsks(p)
      return p
    },
  })
  const add = useMutation({ mutationFn: () => onAddAnyway(headers()) })
  const edit = (next: Partial<typeof s>) => {
    setS({ ...s, ...next })
    connect.reset()
  }

  const tried = connect.data && !connect.data.ok ? connect.data : null
  const oauth = asks?.oauth ?? null
  const issuer = host(oauth?.server.issuer ?? '')
  const manual = oauth?.registration === 'manual'
  const methods: Method[] = [...(oauth ? ['oauth' as const] : []), ...(asks?.auth === 'basic' ? ['basic' as const] : []), 'bearer', 'headers']

  let sub = t('mcp.signIn.subOwn')
  if (method === 'oauth') sub = manual ? t('mcp.signIn.subManual', { issuer }) : t('mcp.signIn.sub')
  else if (asks?.auth === 'bearer') sub = t('mcp.test.tokenSub')
  else if (asks?.auth === 'basic') sub = t('mcp.test.basicSub')
  else if (asks && !oauth) sub = t('mcp.test.unknownSub')

  const ready = {
    oauth: !manual || !!client.id.trim(),
    bearer: !!s.token.trim(),
    basic: !!s.user.trim(),
    headers: Object.keys(pairs(s.headers, true)).length > 0,
  }[method]
  const busy = connect.isPending || add.isPending || oauthPending
  const refused = tried && (tried.headers_refused ? t('mcp.test.refusedSub', { why: tried.error ?? '' }) : `${t('mcp.test.failed')}: ${tried.error ?? ''}`)
  const submit = () => {
    if (!ready || busy) return
    if (method === 'oauth') onOAuth({ scope: scope ?? oauth?.scopes.join(' ') ?? '', client_id: client.id.trim() || null, client_secret: client.secret || null })
    else connect.mutate()
  }

  return (
    <Modal
      title={t('mcp.signIn.title', { name })}
      subtitle={sub}
      onClose={onClose}
      width={480}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          {method !== 'oauth' && tried && !tried.headers_refused && (
            <Button disabled={busy} onClick={() => add.mutate()}>
              {t('mcp.addAnyway')}
            </Button>
          )}
          <Button variant="primary" type="submit" form={form} icon={method === 'oauth' ? <ExternalLink size={14} /> : <PlugZap size={14} />} disabled={!ready || busy}>
            {method === 'oauth' ? t('mcp.signIn.button') : connect.isPending ? t('mcp.connecting') : t('mcp.connect')}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          submit()
        }}
      >
        <Segmented label={t('mcp.method')} value={method} onChange={(m) => (setMethod(m), connect.reset(), add.reset())} options={methods.map((m) => ({ id: m, label: t(`mcp.method.${m}`) }))} className="self-start" />
        {method === 'oauth' && oauth ? (
          manual ? (
            <>
              <p className="text-[12.5px] leading-[1.45] text-fg-2">{t('mcp.test.oauthManual', { issuer })}</p>
              <Copyable value={asks?.redirect_uri ?? ''} />
              <Field label={t('mcp.clientId')}>
                <Input mono value={client.id} onChange={(e) => setClient({ ...client, id: e.target.value })} />
              </Field>
              <Field label={t('mcp.clientSecret')} hint={t('mcp.clientSecretHint')}>
                <Input mono type="password" autoComplete="off" value={client.secret} onChange={(e) => setClient({ ...client, secret: e.target.value })} />
              </Field>
            </>
          ) : (
            <>
              <div className="flex flex-col gap-2 rounded-ui border border-line bg-bg p-3">
                <Facts
                  lines={[
                    [t('mcp.test.server'), issuer],
                    [t('mcp.test.client'), tr('mcp.test.reg', oauth.registration)],
                    [t('mcp.test.resource'), host(oauth.resource)],
                  ]}
                />
              </div>
              <Field label={t('mcp.scopes')} hint={t('mcp.scopesHint')}>
                <Input mono value={scope ?? oauth.scopes.join(' ')} onChange={(e) => setScope(e.target.value)} />
              </Field>
              <p className="text-[12px] leading-[1.4] text-fg-3">{t('mcp.signIn.hint', { issuer, name })}</p>
            </>
          )
        ) : (
          <>
            {asks && !oauth && (
              <div className="flex flex-col gap-2 rounded-ui border border-line bg-bg p-3">
                <Facts
                  lines={[
                    [t('mcp.test.answer'), `HTTP ${asks.status ?? 401}`],
                    [t('mcp.test.asksFor'), asks.auth === 'basic' ? 'Basic' : asks.auth === 'bearer' ? 'Bearer token' : t('mcp.test.notSaid')],
                    ['OAuth', t('mcp.test.notOffered')],
                  ]}
                />
              </div>
            )}
            {method === 'bearer' ? (
              <Field label={t('mcp.token')} hint={t('mcp.tokenHint')}>
                <Input mono autoFocus type="password" autoComplete="off" value={s.token} onChange={(e) => edit({ token: e.target.value })} />
              </Field>
            ) : method === 'basic' ? (
              <>
                <Field label={t('smtp.username')}>
                  <Input mono autoFocus autoComplete="off" value={s.user} onChange={(e) => edit({ user: e.target.value })} />
                </Field>
                <Field label={t('smtp.password')} hint={t('mcp.encrypted')}>
                  <Input mono type="password" autoComplete="new-password" value={s.password} onChange={(e) => edit({ password: e.target.value })} />
                </Field>
              </>
            ) : (
              <Field label={t('mcp.headers')} hint={t('mcp.encrypted')}>
                <Textarea autoFocus spellCheck={false} value={s.headers} onChange={(e) => edit({ headers: e.target.value })} placeholder="X-API-Key: …" className="min-h-[64px] font-mono text-[12.5px]" />
              </Field>
            )}
          </>
        )}
        <ErrorText error={method === 'oauth' ? oauthError : (connect.error ?? add.error ?? refused)} />
      </form>
    </Modal>
  )
}

/** Base64 of the text's UTF-8 bytes, for `Authorization: Basic`. */
const base64 = (text: string) => btoa(String.fromCharCode(...new TextEncoder().encode(text)))

function host(u: string) {
  try {
    return new URL(u).host
  } catch {
    return u
  }
}

export function AgentMcp({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const list = useQuery({ queryKey: ['mcp', agent.id], queryFn: () => api<McpServer[]>(`/api/agents/${agent.id}/mcp`) })
  const [f, setF] = useState<Form>(EMPTY)
  const [probe, setProbe] = useState<McpProbe | null>(null)
  /** The sign-in dialog is open, starting with this way to sign in. */
  const [asking, setAsking] = useState<Method | null>(null)
  const [rowTest, setRowTest] = useState<Record<string, McpProbe | 'busy'>>({})
  const [signInError, setSignInError] = useState('')
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['mcp', agent.id] })
    qc.invalidateQueries({ queryKey: ['agent', agent.id] })
  }
  const http = f.transport === 'http'
  /** `env`: the environment (stdio) or the headers (http) to use. */
  const body = (env: Record<string, string>) => ({
    name: f.name,
    transport: f.transport,
    command: f.command || null,
    args: f.args.trim() ? f.args.trim().split(/\s+/) : [],
    url: f.url.trim() || null,
    env,
  })
  const change = (next: Partial<Form>) => {
    setF({ ...f, ...next })
    if ('transport' in next || 'url' in next || 'command' in next || 'args' in next) setProbe(null)
  }
  const added = () => {
    setF(EMPTY)
    setProbe(null)
    setAsking(null)
    setSignInError('')
    refresh()
  }
  /** Checks the server, and adds it when it answers. */
  const tryWith = async (env: Record<string, string>) => {
    const p = await post<McpProbe>(`/api/agents/${agent.id}/mcp/test`, body(env))
    if (p.ok) {
      const r = await post<{ id: string }>(`/api/agents/${agent.id}/mcp`, body(env))
      setRowTest((t) => ({ ...t, [r.id]: p }))
      added()
    }
    return p
  }
  const env = () => (http ? {} : pairs(f.env, false))

  /** Connect: check the server, then add it, or ask for the sign-in or token it needs. */
  const connect = useMutation({
    mutationFn: async () => {
      setSignInError('')
      const p = await tryWith(env())
      if (p.ok) return
      setProbe(p)
      setAsking(methodFor(p))
    },
  })
  /** Adds it as it is, when the check failed (say, its computer is off). */
  const addWith = async (env: Record<string, string>) => {
    await post(`/api/agents/${agent.id}/mcp`, body(env))
    added()
  }
  const add = useMutation({ mutationFn: () => addWith(env()) })
  const signIn = useSignInWindow((ok, message) => {
    if (ok) added()
    else {
      refresh()
      if (message) setSignInError(message)
    }
  })
  /** An OAuth sign-in: a new server (from the form) or a saved one (`server_id`). */
  const oauthSignIn = useMutation({
    mutationFn: (what: OAuthClient | { server_id: string }) =>
      signIn(async () => {
        setSignInError('')
        const r = await post<{ authorize_url: string }>(`/api/agents/${agent.id}/mcp/oauth`, 'server_id' in what ? what : { name: f.name, url: f.url.trim(), ...what })
        return r.authorize_url
      }),
  })
  const remove = useMutation({ mutationFn: (mid: string) => del(`/api/agents/${agent.id}/mcp/${mid}`), onSuccess: refresh })
  const testRow = async (mid: string) => {
    setRowTest((r) => ({ ...r, [mid]: 'busy' }))
    try {
      const p = await post<McpProbe>(`/api/agents/${agent.id}/mcp/${mid}/test`, {})
      setRowTest((r) => ({ ...r, [mid]: p }))
    } catch (e) {
      setRowTest((r) => ({ ...r, [mid]: { ok: false, auth: 'unknown', error: e instanceof Error ? e.message : String(e) } }))
    }
    refresh()
  }

  const failed = !!probe && !probe.ok && !methodFor(probe)
  const ready = !!f.name.trim() && !!(http ? f.url : f.command).trim()
  const servers = list.data ?? []

  return (
    <div className="flex flex-col gap-4">
      <p className="text-[13px] text-fg-2">{t('mcp.hint')}</p>
      <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
        <Panel title={t('mcp.servers')} action={<span className="font-mono text-[11px] text-fg-3">{servers.length || ''}</span>}>
          {list.data?.length === 0 ? (
            <Empty title={t('mcp.none')}>{t('mcp.noneBody')}</Empty>
          ) : (
            servers.map((m) => {
              const rt = rowTest[m.id]
              const expired = m.auth === 'oauth' && !!m.oauth_error
              return (
                <div key={m.id} className="flex items-center gap-4 border-b border-line p-4 last:border-b-0">
                  <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                    <div className="flex items-center gap-2">
                      <span className="font-mono text-[13px] font-medium">{m.name}</span>
                      <Tag>{m.transport}</Tag>
                      {m.added_by_agent && <span className="text-[11.5px] text-fg-3">{t('mcp.byAgent')}</span>}
                    </div>
                    <span className="truncate font-mono text-[12px] text-fg-2">{m.transport === 'stdio' ? [m.command, ...m.args].join(' ') : m.url}</span>
                    <div className="flex flex-wrap items-center gap-4">
                      <AuthLine m={m} />
                      {expired ? (
                        <span className="inline-flex items-center gap-1.5 text-[11.5px] text-warn">
                          <span className="h-1.5 w-1.5 rounded-full bg-warn" />
                          {t('mcp.signInExpired')}
                        </span>
                      ) : rt === 'busy' ? (
                        <span className="text-[11.5px] text-fg-3">{t('mcp.testing')}</span>
                      ) : rt ? (
                        <span className={cx('inline-flex items-center gap-1.5 text-[11.5px]', rt.ok ? 'text-ok' : 'text-err')}>
                          <span className={cx('h-1.5 w-1.5 rounded-full', rt.ok ? 'bg-ok' : 'bg-err')} />
                          {rt.ok ? (rt.computer ? t('mcp.toolsOn', { n: String(rt.tools ?? 0), computer: rt.computer }) : t('mcp.tools', { n: String(rt.tools ?? 0) })) : rt.error}
                        </span>
                      ) : (
                        m.auth === 'oauth' && (
                          <span className="inline-flex items-center gap-1.5 text-[11.5px] text-ok">
                            <span className="h-1.5 w-1.5 rounded-full bg-ok" />
                            {t('mcp.signedIn')}
                          </span>
                        )
                      )}
                    </div>
                    {expired && <p className="text-[12px] leading-[1.4] text-fg-3">{t('mcp.expiredNote', { why: m.oauth_error ?? '' })}</p>}
                  </div>
                  {agent.can_manage && (
                    <div className="flex items-center gap-3">
                      {expired ? (
                        <Button size="sm" icon={<RefreshCw size={14} />} disabled={oauthSignIn.isPending} onClick={() => oauthSignIn.mutate({ server_id: m.id })}>
                          {t('mcp.reconnect')}
                        </Button>
                      ) : (
                        <Button size="sm" icon={<PlugZap size={14} />} disabled={rt === 'busy'} onClick={() => testRow(m.id)}>
                          {t('mcp.test')}
                        </Button>
                      )}
                      <button className="hit cursor-pointer text-fg-3 hover:text-err" title={t('common.delete')} onClick={() => remove.mutate(m.id)}>
                        <Trash2 size={14} />
                      </button>
                    </div>
                  )}
                </div>
              )
            })
          )}
          {oauthSignIn.error && !asking && (
            <div className="p-4 pt-0">
              <ErrorText error={oauthSignIn.error} />
            </div>
          )}
        </Panel>
        {agent.can_manage && (
          <Panel title={t('mcp.add')} bodyClass="flex flex-col gap-4 p-4">
            <Field label={t('common.name')}>
              <Input mono value={f.name} onChange={(e) => change({ name: e.target.value })} placeholder="github" />
            </Field>
            <Segmented value={f.transport} onChange={(tp) => change({ transport: tp })} options={[{ id: 'stdio', label: t('mcp.stdio') }, { id: 'http', label: 'HTTP' }]} className="self-start" />
            {f.transport === 'stdio' ? (
              <>
                <Field label={t('mcp.command')}>
                  <Input mono value={f.command} onChange={(e) => change({ command: e.target.value })} placeholder="npx" />
                </Field>
                <Field label={t('mcp.args')}>
                  <Input mono value={f.args} onChange={(e) => change({ args: e.target.value })} placeholder="-y @modelcontextprotocol/server-github" />
                </Field>
              </>
            ) : (
              <Field label={t('col.url')}>
                <Input mono value={f.url} onChange={(e) => change({ url: e.target.value })} placeholder="https://mcp.example.com/mcp" />
              </Field>
            )}
            {!http && (
              <Field label={t('mcp.env')} hint={t('mcp.encrypted')}>
                <Textarea value={f.env} onChange={(e) => change({ env: e.target.value })} placeholder="GITHUB_TOKEN=…" className="min-h-[64px] font-mono text-[12.5px]" />
              </Field>
            )}
            {failed && <Failed p={probe} />}
            <ErrorText error={connect.error ?? add.error} />
            <Button variant="primary" icon={<PlugZap size={14} />} disabled={!ready || connect.isPending || add.isPending} onClick={() => connect.mutate()}>
              {connect.isPending ? t('mcp.connecting') : t('mcp.connect')}
            </Button>
            {failed ? (
              <>
                <Button disabled={!ready || add.isPending} onClick={() => add.mutate()}>
                  {t('mcp.addAnyway')}
                </Button>
                <p className="text-[12px] leading-[1.4] text-fg-3">{t('mcp.addAnywayHint')}</p>
              </>
            ) : (
              <p className="text-[12px] leading-[1.4] text-fg-3">{t(http ? 'mcp.connectHint' : 'mcp.connectHintStdio')}</p>
            )}
            {http && ready && (
              <button type="button" className="cursor-pointer self-start text-[12.5px] text-fg-2 underline underline-offset-4 hover:text-fg" onClick={() => setAsking('bearer')}>
                {t('mcp.ownToken')}
              </button>
            )}
          </Panel>
        )}
      </div>
      {asking && (
        <SignIn
          name={f.name}
          start={asking}
          found={probe}
          onHeaders={tryWith}
          onAddAnyway={addWith}
          onOAuth={(client) => oauthSignIn.mutate(client)}
          oauthPending={oauthSignIn.isPending}
          oauthError={oauthSignIn.error ?? (signInError || null)}
          onClose={() => {
            setAsking(null)
            setSignInError('')
            oauthSignIn.reset()
          }}
        />
      )}
    </div>
  )
}
