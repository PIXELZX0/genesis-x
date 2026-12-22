import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CircleCheck, CircleX, ExternalLink, Globe, KeyRound, KeySquare, PlugZap, RefreshCw, Trash2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { api, del, post, type Agent, type McpProbe, type McpServer } from '../api'
import { t, tr } from '../i18n'
import { Button, Copyable, Empty, ErrorText, Field, Input, Modal, Panel, Segmented, Tag, Textarea, cx } from './ui'

type Form = { name: string; transport: 'stdio' | 'http'; command: string; args: string; url: string; env: string }
const EMPTY: Form = { name: '', transport: 'stdio', command: '', args: '', url: '', env: '' }

/** `KEY=value` (stdio) or `Name: value` (http) lines as an object. */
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

function Result({ p }: { p: McpProbe }) {
  let icon = <CircleCheck size={14} className="text-ok" />
  let title = t('mcp.test.ok')
  let sub = ''
  const lines: [string, string][] = []
  if (p.ok) {
    title = p.auth === 'none' ? t('mcp.test.okOpen') : t('mcp.test.ok')
    if (p.server_name) lines.push([t('mcp.test.server'), [p.server_name, p.server_version].filter(Boolean).join(' ')])
    if (p.tools != null) lines.push([t('mcp.test.tools'), String(p.tools)])
    if (p.computer) lines.push([t('mcp.test.computer'), p.computer])
  } else if (p.auth === 'oauth' && p.oauth) {
    icon = <KeyRound size={14} className="text-warn" />
    title = t('mcp.test.oauth')
    sub = p.oauth.registration === 'manual' ? t('mcp.test.oauthManual', { issuer: host(p.oauth.server.issuer) }) : t('mcp.test.oauthSub', { status: String(p.status ?? 401) })
    lines.push([t('mcp.test.server'), host(p.oauth.server.issuer)])
    lines.push([t('mcp.test.client'), tr('mcp.test.reg', p.oauth.registration)])
    if (p.oauth.registration !== 'manual') lines.push([t('mcp.test.resource'), host(p.oauth.resource)])
  } else if (p.auth === 'bearer' || p.auth === 'basic') {
    icon = <KeySquare size={14} className="text-warn" />
    title = p.headers_refused ? t('mcp.test.refused') : t('mcp.test.token')
    sub = p.headers_refused ? t('mcp.test.refusedSub') : p.auth === 'basic' ? t('mcp.test.basicSub') : t('mcp.test.tokenSub')
    lines.push([t('mcp.test.answer'), `HTTP ${p.status ?? ''}`.trim()])
    lines.push([t('mcp.test.asksFor'), p.auth === 'basic' ? 'Basic' : 'Bearer token'])
    lines.push(['OAuth', t('mcp.test.notOffered')])
  } else {
    icon = <CircleX size={14} className="text-err" />
    title = t('mcp.test.failed')
    sub = p.error ?? ''
    if (p.computer) lines.push([t('mcp.test.computer'), p.computer])
  }
  return (
    <div className="flex flex-col gap-2 rounded-ui border border-line-strong bg-[#111] p-3">
      <div className="flex items-center gap-2 text-[13px] font-semibold">
        {icon}
        {title}
      </div>
      {sub && <p className="text-[12px] leading-[1.45] text-fg-2">{sub}</p>}
      {lines.map(([k, v]) => (
        <div key={k} className="flex items-center gap-2 text-[12px]">
          <span className="w-[92px] shrink-0 text-fg-3">{k}</span>
          <span className="min-w-0 truncate font-mono text-fg">{v}</span>
        </div>
      ))}
    </div>
  )
}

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
  const [scope, setScope] = useState('')
  const [client, setClient] = useState({ id: '', secret: '' })
  const [rowTest, setRowTest] = useState<Record<string, McpProbe | 'busy'>>({})
  const [signInError, setSignInError] = useState('')
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['mcp', agent.id] })
    qc.invalidateQueries({ queryKey: ['agent', agent.id] })
  }
  const http = f.transport === 'http'
  const body = () => ({
    name: f.name,
    transport: f.transport,
    command: f.command || null,
    args: f.args.trim() ? f.args.trim().split(/\s+/) : [],
    url: f.url.trim() || null,
    env: pairs(f.env, http),
  })
  const change = (next: Partial<Form>) => {
    setF({ ...f, ...next })
    if ('transport' in next || 'url' in next || 'command' in next || 'args' in next) setProbe(null)
  }

  /** Connect: check the server, then add it, or ask for the sign-in or token it needs. */
  const connect = useMutation({
    mutationFn: async () => {
      setSignInError('')
      const p = await post<McpProbe>(`/api/agents/${agent.id}/mcp/test`, body())
      setProbe(p)
      setScope(p.oauth?.scopes.join(' ') ?? '')
      if (!p.ok) return
      const r = await post<{ id: string }>(`/api/agents/${agent.id}/mcp`, body())
      setRowTest((t) => ({ ...t, [r.id]: p }))
      setF(EMPTY)
      setProbe(null)
      refresh()
    },
  })
  /** Adds it as it is, when the check failed (say, its computer is off). */
  const add = useMutation({
    mutationFn: () => post(`/api/agents/${agent.id}/mcp`, body()),
    onSuccess: () => {
      setF(EMPTY)
      setProbe(null)
      refresh()
    },
  })
  const signIn = useSignInWindow((ok, message) => {
    refresh()
    if (ok) {
      setF(EMPTY)
      setProbe(null)
      setClient({ id: '', secret: '' })
      setSignInError('')
    } else if (message) setSignInError(message)
  })
  /** An OAuth sign-in: a new server (from the form) or a saved one (`serverId`). */
  const oauthSignIn = useMutation({
    mutationFn: (serverId?: string) =>
      signIn(async () => {
        setSignInError('')
        const r = await post<{ authorize_url: string }>(
          `/api/agents/${agent.id}/mcp/oauth`,
          serverId
            ? { server_id: serverId }
            : { name: f.name, url: f.url.trim(), env: pairs(f.env, true), scope, client_id: client.id || null, client_secret: client.secret || null },
        )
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

  const oauth = !!probe && !probe.ok && probe.auth === 'oauth' && !!probe.oauth
  const manual = oauth && probe?.oauth?.registration === 'manual'
  const token = !!probe && !probe.ok && (probe.auth === 'bearer' || probe.auth === 'basic')
  const failed = !!probe && !probe.ok && !oauth && !token
  const closeSignIn = () => {
    setProbe(null)
    setSignInError('')
  }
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
                        <Button size="sm" icon={<RefreshCw size={14} />} disabled={oauthSignIn.isPending} onClick={() => oauthSignIn.mutate(m.id)}>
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
          {oauthSignIn.error && !oauth && (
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
            {(token || failed) && <Result p={probe!} />}
            <Field label={http ? t('mcp.headers') : t('mcp.env')} hint={t('mcp.encrypted')}>
              <Textarea
                value={f.env}
                onChange={(e) => change({ env: e.target.value })}
                placeholder={http ? 'Authorization: Bearer …' : 'GITHUB_TOKEN=…'}
                className={cx('min-h-[64px] font-mono text-[12.5px]', token && 'border-fg-2')}
              />
            </Field>
            <ErrorText error={connect.error ?? add.error} />
            <Button
              variant="primary"
              icon={<PlugZap size={14} />}
              disabled={!f.name.trim() || connect.isPending || add.isPending || (http ? !f.url.trim() : !f.command.trim())}
              onClick={() => connect.mutate()}
            >
              {connect.isPending ? t('mcp.connecting') : t('mcp.connect')}
            </Button>
            {failed ? (
              <>
                <Button disabled={!f.name.trim() || add.isPending} onClick={() => add.mutate()}>
                  {t('mcp.addAnyway')}
                </Button>
                <p className="text-[12px] leading-[1.4] text-fg-3">{t('mcp.addAnywayHint')}</p>
              </>
            ) : (
              !token && <p className="text-[12px] leading-[1.4] text-fg-3">{t('mcp.connectHint')}</p>
            )}
          </Panel>
        )}
      </div>
      {oauth && (
        <Modal
          title={t('mcp.signIn.title', { name: f.name })}
          subtitle={manual ? t('mcp.signIn.subManual', { issuer: host(probe!.oauth!.server.issuer) }) : t('mcp.signIn.sub')}
          onClose={closeSignIn}
          width={480}
          footer={
            <>
              <Button onClick={closeSignIn}>{t('common.cancel')}</Button>
              <Button
                variant="primary"
                icon={<ExternalLink size={14} />}
                disabled={oauthSignIn.isPending || (manual && !client.id.trim())}
                onClick={() => oauthSignIn.mutate(undefined)}
              >
                {t('mcp.signIn.button')}
              </Button>
            </>
          }
        >
          {manual ? (
            <>
              <p className="text-[12.5px] leading-[1.45] text-fg-2">{t('mcp.test.oauthManual', { issuer: host(probe!.oauth!.server.issuer) })}</p>
              <Copyable value={probe!.redirect_uri ?? ''} />
              <Field label={t('mcp.clientId')}>
                <Input mono value={client.id} onChange={(e) => setClient({ ...client, id: e.target.value })} />
              </Field>
              <Field label={t('mcp.clientSecret')} hint={t('mcp.clientSecretHint')}>
                <Input mono type="password" value={client.secret} onChange={(e) => setClient({ ...client, secret: e.target.value })} />
              </Field>
            </>
          ) : (
            <>
              <div className="flex flex-col gap-2 rounded-ui border border-line bg-bg p-3">
                {[
                  [t('mcp.test.server'), host(probe!.oauth!.server.issuer)],
                  [t('mcp.test.client'), tr('mcp.test.reg', probe!.oauth!.registration)],
                  [t('mcp.test.resource'), host(probe!.oauth!.resource)],
                ].map(([k, v]) => (
                  <div key={k} className="flex items-center gap-2 text-[12px]">
                    <span className="w-[92px] shrink-0 text-fg-3">{k}</span>
                    <span className="min-w-0 truncate font-mono text-fg">{v}</span>
                  </div>
                ))}
              </div>
              <Field label={t('mcp.scopes')} hint={t('mcp.scopesHint')}>
                <Input mono value={scope} onChange={(e) => setScope(e.target.value)} />
              </Field>
              <p className="text-[12px] leading-[1.4] text-fg-3">{t('mcp.signIn.hint', { issuer: host(probe!.oauth!.server.issuer), name: f.name })}</p>
            </>
          )}
          <ErrorText error={oauthSignIn.error ?? (signInError || null)} />
        </Modal>
      )}
    </div>
  )
}
