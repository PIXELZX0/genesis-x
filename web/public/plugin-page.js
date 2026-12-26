/*
 * For pages of plugins (`pages` in a plugin's `panel`): <script src="/plugin-page.js"></script>.
 * Gives them `gx`, their way to the panel around them. See docs/plugins.md.
 */
;(() => {
  let port
  let next = 0
  const waiting = new Map()
  const listeners = new Set()
  let ready
  const gx = {
    /** {user, org, lang, path, page, scheme, vars}, once `gx.ready` is done. */
    context: null,
    ready: new Promise((r) => (ready = r)),
    /** Calls the plugin's own HTTP API as the person who is signed in. */
    async api(path, { method, body } = {}) {
      await gx.ready
      const plain = body === undefined || typeof body === 'string' || body instanceof Blob || body instanceof ArrayBuffer
      const id = ++next
      const answer = new Promise((ok, fail) => waiting.set(id, { ok, fail }))
      port.postMessage({
        id,
        type: 'api',
        path,
        method: method ?? (body === undefined ? 'GET' : 'POST'),
        body: plain ? body : JSON.stringify(body),
        contentType: plain ? (typeof body === 'string' ? 'text/plain;charset=utf-8' : (body?.type ?? undefined)) : 'application/json',
      })
      const { status, headers, bytes } = await answer
      const text = () => new TextDecoder().decode(bytes)
      const json = (headers['content-type'] ?? '').includes('json')
      return { ok: status >= 200 && status < 300, status, headers, bytes, text: text(), data: json && bytes.byteLength ? JSON.parse(text()) : null }
    },
    /** Opens a page of the panel: gx.navigate('/agents'). */
    async navigate(path) {
      await gx.ready
      port.postMessage({ type: 'navigate', path })
    },
    /** Calls back with the context now and whenever it changes. */
    onContext(f) {
      listeners.add(f)
      if (gx.context) f(gx.context)
      return () => listeners.delete(f)
    },
  }
  const style = document.createElement('style')
  style.textContent =
    ":where(html){font:14px/1.5 'Geist Variable',ui-sans-serif,system-ui,'Apple SD Gothic Neo','Malgun Gothic','Noto Sans KR',sans-serif;color:var(--color-fg);background:transparent}:where(body){margin:0}"
  document.head.prepend(style)
  const use = (context) => {
    gx.context = context
    const root = document.documentElement
    for (const [k, v] of Object.entries(context.vars)) root.style.setProperty(k, v)
    root.style.colorScheme = context.scheme
    root.lang = context.lang
    listeners.forEach((f) => f(context))
  }
  addEventListener('message', (e) => {
    if (port || e.source !== parent || e.data?.gx !== 'port') return
    port = e.ports[0]
    port.onmessage = ({ data }) => {
      if (data.type === 'context') return use(data.context)
      const w = waiting.get(data.id)
      waiting.delete(data.id)
      if (data.error !== undefined) w?.fail(new Error(data.error))
      else w?.ok(data)
    }
    use(e.data.context)
    ready(gx.context)
    const size = () => port.postMessage({ type: 'height', height: document.body?.getBoundingClientRect().height ?? 0 })
    const watch = () => (new ResizeObserver(size).observe(document.body), size())
    if (document.body) watch()
    else addEventListener('DOMContentLoaded', watch)
  })
  window.gx = gx
  parent.postMessage({ gx: 'hello' }, '*')
})()
