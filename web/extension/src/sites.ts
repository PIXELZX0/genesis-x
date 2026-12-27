/** Which sites agents may use: the person answers once for each, and the browser grants it. */
import { api, granted, load, pattern, save, type Answer, type Ask } from './env'

const ASK_MS = 120_000
const waiting = new Map<number, { ask: Ask; done: (a: Answer | null) => void; answer: Promise<Answer | null> }>()
let next = Date.now()
let changed = () => {}
export const onAsks = (f: () => void) => void (changed = f)
export const asks = () => [...waiting.values()].map((w) => w.ask)

/** Sites allowed until the browser closes. */
const once = async () => ((await api.storage.session.get('once')).once ?? {}) as Record<string, true>

/** Whether agents may use the page's site now, without asking. */
export async function allowed(url: string): Promise<boolean> {
  const p = pattern(url)
  if (!p) return false
  const { host } = new URL(url)
  const { server, sites = {} } = await load()
  if (server && new URL(server).host === host) return false
  if (sites[host] === 'never') return false
  return (sites[host] === 'always' || host in (await once())) && granted(p)
}

/** Lets agents on the page's site, asking the person when they have not answered yet. Returns its host. */
export async function ensure(url: string, agent: string): Promise<string> {
  const p = pattern(url)
  if (!p) throw new Error(url ? 'Only http and https pages can be used.' : 'The tab shows no web page.')
  const { host } = new URL(url)
  const { server, sites = {} } = await load()
  // Or an agent could approve its own requests there.
  if (server && new URL(server).host === host) throw new Error('Agents cannot use the Genesis X panel in this browser.')
  if (sites[host] === 'never') throw new Error(`The person does not let agents use ${host}. Do not try it again.`)
  if (await allowed(url)) return host
  let w = [...waiting.values()].find((x) => x.ask.host === host && x.ask.agent === agent)
  if (!w) {
    const id = ++next
    let done!: (a: Answer | null) => void
    const answer = new Promise<Answer | null>((r) => (done = r))
    w = { ask: { id, agent, host, pattern: p }, done, answer }
    waiting.set(id, w)
    const timer = setTimeout(() => done(null), ASK_MS)
    void answer.then(() => {
      clearTimeout(timer)
      waiting.delete(id)
      changed()
    })
    changed()
  }
  const answer = await w.answer
  if (answer === null) throw new Error(`The person did not answer whether you may use ${host}.`)
  if (answer === 'never') throw new Error(`The person does not let agents use ${host}. Do not try it again.`)
  if (!(await allowed(url))) throw new Error(`The browser did not allow access to ${host}.`)
  return host
}

export async function answer(id: number, a: Answer) {
  const w = waiting.get(id)
  if (!w) return
  const { host } = w.ask
  if (a === 'once') await api.storage.session.set({ once: { ...(await once()), [host]: true } })
  else await save({ sites: { ...(await load()).sites, [host]: a } })
  // Every agent waiting for the same site has its answer.
  for (const x of waiting.values()) if (x.ask.host === host) x.done(a)
}

export function dropAsks() {
  for (const w of waiting.values()) w.done(null)
}
