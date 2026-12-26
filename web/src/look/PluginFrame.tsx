/**
 * A page of a plugin. Its files run in a sandboxed frame with an origin of its own, so its scripts
 * reach neither the panel nor the API. What it may do goes through a port the panel hands it
 * (web/public/plugin-page.js is the other end): call the plugin's own HTTP API as the person who
 * is signed in, open pages of the panel, and say how high it is.
 */
import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import type { PanelPage } from '../api'
import { useOrg } from '../ctx'
import { useLang } from '../i18n'
import { onColors, useLook } from './look'

const SANDBOX = 'allow-scripts allow-forms allow-popups allow-modals allow-downloads'
const TOKENS = 'bg surface raised sunken canvas line line-strong ink on-ink fg fg-2 fg-3 field ok idle err warn run'.split(' ')

/** The theme's colours, so that a plugin's page looks like the panel around it. */
function colors() {
  const css = getComputedStyle(document.documentElement)
  const vars: Record<string, string> = Object.fromEntries(TOKENS.map((n) => [`--color-${n}`, css.getPropertyValue(`--color-${n}`).trim()]))
  for (const n of ['--radius-ui', '--radius-card']) vars[n] = css.getPropertyValue(n).trim()
  return { vars, scheme: css.colorScheme.includes('light') && !css.colorScheme.includes('dark') ? 'light' : 'dark' }
}

type Ask = { id?: number; type?: string; path?: unknown; method?: unknown; body?: unknown; contentType?: unknown; height?: unknown }

export function PluginFrame({ page, path = '', auto, className }: { page: PanelPage; path?: string; auto?: boolean; className?: string }) {
  const { org, me } = useOrg()
  const { lang } = useLang()
  const nav = useNavigate()
  const frame = useRef<HTMLIFrameElement>(null)
  const port = useRef<MessagePort | null>(null)
  /** Until the plugin's document is there (its `load`) it may ask for the port; what the frame shows later may not. */
  const asking = useRef(true)
  const [height, setHeight] = useState(page.height ?? 160)
  const context = () => ({ user: { id: me.id, name: me.name }, org: { id: org.id, name: org.name, role: org.role }, lang, path, page: page.name, ...colors() })
  const now = { context, nav }
  const latest = useRef(now)
  latest.current = now

  useEffect(() => {
    const api = `/api/orgs/${org.id}/plugin-api/${encodeURIComponent(page.plugin)}`
    asking.current = true
    const answer = async (p: MessagePort, m: Ask) => {
      if (m.type === 'height' && typeof m.height === 'number') setHeight(Math.min(4000, Math.max(24, Math.ceil(m.height))))
      if (m.type === 'navigate' && typeof m.path === 'string' && /^\/(?![/\\])/.test(m.path)) latest.current.nav(m.path)
      if (m.type !== 'api') return
      try {
        const url = new URL(api + String(m.path ?? '/'), location.origin)
        // `..` must not lead out of the plugin's own API.
        if (url.origin !== location.origin || !url.pathname.startsWith(`${api}/`)) throw new Error('not a path of this plugin’s API')
        const body = typeof m.body === 'string' || m.body instanceof Blob || m.body instanceof ArrayBuffer ? m.body : undefined
        const r = await fetch(url, {
          method: String(m.method ?? 'GET'),
          credentials: 'same-origin',
          body,
          headers: body !== undefined && typeof m.contentType === 'string' ? { 'content-type': m.contentType } : undefined,
        })
        const headers = Object.fromEntries(['content-type', 'x-total-count', 'x-request-id'].flatMap((h) => (r.headers.has(h) ? [[h, r.headers.get(h)!]] : [])))
        const bytes = await r.arrayBuffer()
        p.postMessage({ id: m.id, status: r.status, headers, bytes }, [bytes])
      } catch (e) {
        p.postMessage({ id: m.id, error: e instanceof Error ? e.message : String(e) })
      }
    }
    const hello = (e: MessageEvent) => {
      if (!asking.current || !frame.current || e.source !== frame.current.contentWindow || e.data?.gx !== 'hello') return
      asking.current = false
      const c = new MessageChannel()
      port.current = c.port1
      c.port1.onmessage = (m) => void answer(c.port1, (m.data ?? {}) as Ask)
      frame.current.contentWindow!.postMessage({ gx: 'port', context: latest.current.context() }, '*', [c.port2])
    }
    window.addEventListener('message', hello)
    return () => {
      window.removeEventListener('message', hello)
      port.current?.close()
      port.current = null
    }
  }, [org.id, page.plugin, page.src])

  // Where the person is in the page, their language and the theme's colours, as they change.
  useEffect(() => {
    const tell = () => port.current?.postMessage({ type: 'context', context: latest.current.context() })
    tell()
    return onColors(tell)
  }, [path, lang, org.name, org.role])

  return (
    <iframe
      ref={frame}
      key={`${org.id} ${page.src}`}
      src={page.src}
      onLoad={() => (asking.current = false)}
      title={page.title}
      sandbox={SANDBOX}
      referrerPolicy="no-referrer"
      data-gx="plugin-frame"
      className={className ?? 'block w-full border-0'}
      style={auto ? { height } : undefined}
    />
  )
}

/** `<gx-frame page="…">`: a plugin's page inside another page. */
export function LookFrame({ plugin, page, height }: { plugin: string; page: string; height?: number }) {
  const p = useLook().pages.find((x) => x.plugin === plugin && x.name === page)
  if (!p) return null
  return <PluginFrame page={height ? { ...p, height } : p} auto />
}
