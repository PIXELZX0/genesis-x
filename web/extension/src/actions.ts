/** What agents do in this browser: the actions of the server's `user_browser` tool. */
import { ALL, api, granted, isFirefox, load, pattern } from './env'
import { inPage, type PageArgs, type PageResult } from './inPage'
import { allowed, ensure } from './sites'

export interface Args extends Omit<PageArgs, 'host'> {
  agent: string
  session: string
  tab?: number
  url?: string
  offset?: number
  seconds?: number
}
export interface Result {
  text?: string
  site?: string
  image?: { media_type: string; data: string }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
/** One result's text; the rest is there with `offset`. */
const PART = 20_000

/** The tab each conversation last used. */
const lastKey = (session: string) => `tab:${session}`
const remember = (session: string, tab: number) => api.storage.session.set({ [lastKey(session)]: tab })
async function lastTab(session: string): Promise<chrome.tabs.Tab | undefined> {
  const id = (await api.storage.session.get(lastKey(session)))[lastKey(session)] as number | undefined
  return id === undefined ? undefined : api.tabs.get(id).catch(() => undefined)
}

/** The tab an action is about, on a site the person allows (asking them if need be). */
async function use(a: Args): Promise<{ id: number; tab: chrome.tabs.Tab; host: string }> {
  let tab = a.tab === undefined ? await lastTab(a.session) : await api.tabs.get(a.tab).catch(() => undefined)
  if (!tab && a.tab !== undefined) throw new Error(`There is no tab ${a.tab}. List them with tabs.`)
  tab ??= (await api.tabs.query({ active: true, lastFocusedWindow: true }))[0]
  if (tab?.id === undefined) throw new Error('No tab is open.')
  const id = tab.id
  tab = await settled(id, 10_000)
  const host = await ensure(tab.url ?? '', a.agent)
  // They may have moved on while they were asked.
  tab = await api.tabs.get(id)
  if (new URL(tab.url ?? 'about:blank').host !== host) throw new Error('The tab went to another site meanwhile. Try again.')
  await remember(a.session, id)
  return { id, tab, host }
}

/** Waits until a tab has loaded, or for `ms`. */
async function settled(id: number, ms = 20_000) {
  const until = Date.now() + ms
  let tab = await api.tabs.get(id)
  while (tab.status === 'loading' && Date.now() < until) {
    await sleep(150)
    tab = await api.tabs.get(id)
  }
  return tab
}

async function run(id: number, op: Parameters<typeof inPage>[0], args: PageArgs): Promise<PageResult> {
  // Undefined does not travel.
  const plain = JSON.parse(JSON.stringify(args)) as PageArgs
  const [r] = await api.scripting.executeScript({ target: { tabId: id }, func: inPage, args: [op, plain] })
  const out = r?.result as PageResult | undefined
  if (!out) throw new Error('The page did not answer. It may still be loading.')
  if (out.error) throw new Error(out.error)
  return out
}

/** Where a tab is, without telling about a site the person has not allowed. */
async function where(tab: chrome.tabs.Tab) {
  const url = tab.url ?? ''
  if (await allowed(url)) return `Tab ${tab.id}: ${tab.title || 'untitled'} · ${url}`
  return `Tab ${tab.id} is now on ${URL.canParse(url) ? new URL(url).host || 'a page of the browser' : 'an empty page'}, a site you may not use yet.`
}

function part(text: string, offset = 0) {
  const from = Math.max(0, Math.floor(offset))
  const rest = text.slice(from, from + PART)
  const left = text.length - from - rest.length
  return left > 0 ? `${rest}\n… (${left} more characters: go on with offset ${from + PART})` : rest
}

/** After something that may load a page. */
async function after(id: number) {
  await sleep(400)
  return where(await settled(id))
}

async function open(url: string | undefined, a: Args): Promise<Result> {
  const site = await ensure(url ?? '', a.agent)
  const tab = await api.tabs.create({ url, active: false })
  await remember(a.session, tab.id!)
  return { site, text: `Opened. ${await after(tab.id!)}` }
}

export async function act(action: string, a: Args): Promise<Result> {
  if (action === 'tabs') {
    const tabs = (await api.tabs.query({})).filter((t) => t.url)
    const mine = await Promise.all(tabs.map((t) => allowed(t.url!)))
    const list = tabs.filter((_, i) => mine[i]).map((t) => `- ${t.id}${t.active ? ' (in front)' : ''}: ${t.title} · ${t.url}`)
    const hidden = tabs.length - list.length
    return { text: [list.join('\n') || 'No tab is on a site you may use yet.', hidden ? `${hidden} more on sites the person has not allowed. Without tab, snapshot asks them about the one they are looking at.` : ''].filter(Boolean).join('\n') }
  }
  if (action === 'open') return open(a.url, a)
  if (action === 'navigate') {
    // Never away from a page the person is looking at, unless it was named.
    if (a.tab === undefined && !(await lastTab(a.session))) return open(a.url, a)
    const { id } = await use(a)
    const site = await ensure(a.url ?? '', a.agent)
    await api.tabs.update(id, { url: a.url })
    return { site, text: await after(id) }
  }
  if (action === 'wait' && !a.text) {
    const s = Math.min(20, Math.max(0, a.seconds ?? 2))
    await sleep(s * 1000)
    return { text: `Waited ${s} s.` }
  }

  const { id, tab, host } = await use(a)
  const page: PageArgs = { host, ref: a.ref, text: a.text, append: a.append, submit: a.submit, value: a.value, key: a.key, direction: a.direction }
  switch (action) {
    case 'back':
    case 'forward':
      await (action === 'back' ? api.tabs.goBack(id) : api.tabs.goForward(id)).catch(() => Promise.reject(new Error(`There is no page to go ${action} to.`)))
      return { site: host, text: await after(id) }
    case 'reload':
      await api.tabs.reload(id)
      return { site: host, text: await after(id) }
    case 'close':
      await api.tabs.remove(id)
      return { site: host, text: `Closed tab ${id}.` }
    case 'snapshot':
    case 'text': {
      const r = await run(id, action, page.ref === undefined ? { host } : { host, ref: page.ref })
      return { site: host, text: `${await where(await api.tabs.get(id))}\n\n${part(r.text ?? '', a.offset)}` }
    }
    case 'scroll':
      return { site: host, text: (await run(id, 'scroll', page)).text }
    case 'click':
    case 'type':
    case 'select':
    case 'press': {
      const r = await run(id, action, page)
      if (r.open) return open(r.open, a)
      return { site: host, text: `${r.text} ${await after(id)}` }
    }
    case 'wait': {
      const until = Date.now() + Math.min(20, Math.max(0, a.seconds ?? 10)) * 1000
      do {
        if ((await run(id, 'has', { host, text: a.text })).text) return { site: host, text: `${JSON.stringify(a.text)} is on the page.` }
        await sleep(400)
      } while (Date.now() < until)
      return { site: host, text: `${JSON.stringify(a.text)} did not show up in time.` }
    }
    case 'screenshot': {
      if (!(await granted(ALL))) throw new Error('The person has not turned on "Screenshots for agents" in the extension\'s settings. Use snapshot, or ask them to turn it on.')
      const options = { format: 'jpeg', quality: 70 } as const
      let shot: string
      if (isFirefox) shot = await (api.tabs as unknown as { captureTab: (id: number, o: typeof options) => Promise<string> }).captureTab(id, options)
      else {
        // Chrome pictures only the tab in front.
        if (!tab.active) {
          await api.tabs.update(id, { active: true })
          await sleep(300)
        }
        shot = await api.tabs.captureVisibleTab(tab.windowId, options)
      }
      // Not of what came in front of it in the meantime.
      const now = await api.tabs.get(id)
      if (new URL(now.url ?? 'about:blank').host !== host || (!isFirefox && !now.active)) throw new Error('The tab changed while the picture was taken. Try again.')
      return { site: host, text: await where(now), image: { media_type: 'image/jpeg', data: shot.split(',')[1] } }
    }
  }
  throw new Error(`This version of the extension does not know ${action}. Ask the person to update it.`)
}

/** A page's text for the person's own message (they asked for it). */
export async function pageText(tabId: number, url: string): Promise<string> {
  return (await run(tabId, 'text', { host: new URL(url).host })).text ?? ''
}

export const serverHost = async () => {
  const { server } = await load()
  return server ? new URL(server).host : null
}
export { pattern }
