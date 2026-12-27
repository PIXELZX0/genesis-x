/** Keeps the browser connected to the server for agents, signs in, and fills the page's menu. */
import { act, pageText, type Args } from './actions'
import { api, browserName, isFirefox, load, save, type Clip, type State, type ToBackground } from './env'
import { answer, asks, dropAsks, onAsks } from './sites'

const action = api.action ?? (api as unknown as { browserAction: typeof chrome.action }).browserAction

// ---------------------------------------------------------------- the connection

let ws: WebSocket | null = null
/** What the socket was opened for: server, organization and token. */
let wsKey = ''
let up = false
let retry = 0
let retryTimer: ReturnType<typeof setTimeout> | undefined

function drop() {
  const old = ws
  ws = null
  up = false
  wsKey = ''
  old?.close()
}

/** Opens, keeps or closes the connection, as the settings say. */
async function connect() {
  const { server, token, org, access } = await load()
  const key = server && token && org && access ? `${server} ${org} ${token}` : ''
  if (key === wsKey && (!key || ws)) return
  clearTimeout(retryTimer)
  drop()
  if (!key || !server) {
    dropAsks()
    return tell()
  }
  wsKey = key
  const s = new WebSocket(`${server.replace(/^http/, 'ws')}/api/orgs/${org}/devices/connect`, ['genesis-x', `gx-token.${token}`])
  ws = s
  // Messages also keep Chrome from stopping this worker.
  const alive = setInterval(() => s.readyState === WebSocket.OPEN && s.send('{"type":"ping"}'), 20_000)
  s.onopen = () => {
    up = true
    retry = 0
    s.send(JSON.stringify({ type: 'hello', name: browserName(), model: isFirefox ? 'Firefox' : 'Chrome', services: ['browser'] }))
    tell()
  }
  s.onmessage = (e) => {
    const m = JSON.parse(String(e.data)) as { type?: string; id?: number; service?: string; action?: string; args?: Args }
    if (m.type === 'call' && m.service === 'browser') void call(s, m.id!, m.action!, m.args!)
  }
  s.onclose = () => {
    clearInterval(alive)
    if (ws !== s) return
    ws = null
    wsKey = ''
    up = false
    tell()
    void checkSignIn()
    retryTimer = setTimeout(() => void connect(), Math.min(30_000, 1000 * 2 ** retry++))
  }
}

/** A socket does not say why it closed: ask whether the sign-in still holds. */
async function checkSignIn() {
  const { server, token } = await load()
  if (!server || !token) return
  const r = await fetch(`${server}/api/me`, { headers: { authorization: `Bearer ${token}` }, credentials: 'omit' }).catch(() => null)
  if (r?.status === 401 && (await load()).token === token) await api.storage.local.remove('token')
}

/** One thing at a time for each conversation, in the order the agent asked. */
const queues = new Map<string, Promise<void>>()
function call(s: WebSocket, id: number, what: string, args: Args) {
  const job = async () => {
    let reply: object
    try {
      if (!(await load()).access) throw new Error('The person turned agent access off.')
      reply = { result: await act(what, args) }
    } catch (e) {
      reply = { error: e instanceof Error ? e.message : String(e) }
    }
    if (s.readyState === WebSocket.OPEN) s.send(JSON.stringify({ type: 'result', id, ...reply }))
  }
  const q = (queues.get(args.session) ?? Promise.resolve()).then(job)
  queues.set(args.session, q)
  return q.finally(() => queues.get(args.session) === q && queues.delete(args.session))
}

// ---------------------------------------------------------------- the panel and the questions

/** The side panels and question windows that are open. */
const ports = new Set<chrome.runtime.Port>()
let askWindow: number | undefined

const state = (): State => ({ type: 'state', asks: asks(), connected: up })

function tell() {
  for (const p of ports) p.postMessage(state())
  const n = asks().length
  void action.setBadgeText({ text: n ? String(n) : '' })
}

api.runtime.onConnect.addListener((port) => {
  if (port.sender?.id !== api.runtime.id) return
  ports.add(port)
  port.onDisconnect.addListener(() => ports.delete(port))
  port.postMessage(state())
  void connect()
})

onAsks(() => {
  tell()
  // Nobody sees the question while the side panel is closed.
  if (asks().length && ![...ports].some((p) => p.name === 'panel') && askWindow === undefined) {
    askWindow = -1
    void api.windows.create({ url: api.runtime.getURL('ask.html'), type: 'popup', width: 420, height: 260 }).then(
      (w) => (askWindow = w?.id),
      () => (askWindow = undefined),
    )
  }
})
api.windows.onRemoved.addListener((id) => {
  if (id === askWindow) askWindow = undefined
})

api.runtime.onMessage.addListener((m: ToBackground, sender) => {
  // Only the extension's own pages.
  if (sender.id !== api.runtime.id || !sender.url?.startsWith(api.runtime.getURL(''))) return
  if (m.type === 'answer') void answer(m.id, m.answer)
  if (m.type === 'signOut') void signOut()
})

async function signOut() {
  const { server, token } = await load()
  await api.storage.local.remove(['token', 'org', 'access'])
  if (server && token) await fetch(`${server}/api/auth/logout`, { method: 'POST', headers: { authorization: `Bearer ${token}` }, credentials: 'omit' }).catch(() => {})
}

// ---------------------------------------------------------------- signing in

/** Reads the code the /connect-browser page put in its address, in the tab the extension opened. */
api.tabs.onUpdated.addListener((tabId, change) => {
  if (change.url?.includes('#')) void signIn(tabId, change.url)
})

async function signIn(tabId: number, url: string) {
  const { signIn: s } = (await api.storage.session.get('signIn')) as { signIn?: { tab: number; server: string; verifier: string; state: string } }
  if (!s || s.tab !== tabId || !url.startsWith(`${s.server}/connect-browser#`)) return
  const p = new URLSearchParams(new URL(url).hash.slice(1))
  if (p.get('state') !== s.state || !p.get('code')) return
  await api.storage.session.remove('signIn')
  const fail = (error: string) => api.storage.session.set({ signInError: error })
  try {
    const r = await fetch(`${s.server}/api/auth/extension-code/session`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      credentials: 'omit',
      body: JSON.stringify({ code: p.get('code'), verifier: s.verifier, device: browserName() }),
    })
    const d = (await r.json()) as { token?: string; error?: string }
    if (!d.token) return void fail(d.error ?? r.statusText)
    await api.storage.local.remove(['org', 'access'])
    await save({ server: s.server, token: d.token })
    await api.tabs.remove(tabId).catch(() => {})
  } catch (e) {
    await fail(e instanceof Error ? e.message : String(e))
  }
}

// ---------------------------------------------------------------- the toolbar button and the page's menu

/** Has to come first in a click's handler: browsers open it only right after one. */
function openPanel(tab?: chrome.tabs.Tab) {
  if (isFirefox) return void (api as unknown as { sidebarAction: { open: () => Promise<void> } }).sidebarAction.open()
  if (tab?.windowId !== undefined) void api.sidePanel.open({ windowId: tab.windowId })
}
action.onClicked.addListener((tab) => openPanel(tab))

api.runtime.onInstalled.addListener(() => {
  api.contextMenus.create({ id: 'selection', title: api.i18n.getMessage('menuSelection'), contexts: ['selection'] })
  api.contextMenus.create({ id: 'page', title: api.i18n.getMessage('menuPage'), contexts: ['page'] })
})
api.contextMenus.onClicked.addListener((info, tab) => {
  openPanel(tab)
  void clip(info, tab)
})

async function clip(info: chrome.contextMenus.OnClickData, tab?: chrome.tabs.Tab) {
  const url = tab?.url ?? info.pageUrl ?? ''
  const kind = info.menuItemId === 'selection' ? 'selection' : 'page'
  const text = kind === 'selection' ? (info.selectionText ?? '') : tab?.id === undefined ? '' : await pageText(tab.id, url).catch(() => '')
  if (text) await api.storage.session.set({ clip: { kind, url, title: tab?.title ?? '', text } satisfies Clip })
}

// ---------------------------------------------------------------- starting

api.storage.onChanged.addListener((c, area) => {
  if (area === 'local' && ['server', 'token', 'org', 'access'].some((k) => k in c)) void connect()
})
// Without a listener for it, Chrome does not start the worker with the browser.
api.runtime.onStartup.addListener(() => void connect())
api.alarms.onAlarm.addListener(() => void connect())
void api.alarms.create('connect', { periodInMinutes: 1 })
void action.setBadgeBackgroundColor({ color: '#f59e0b' })
void connect()
