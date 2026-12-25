import { useSyncExternalStore, type ComponentType, type ReactNode } from 'react'

/**
 * A component in a file of its own. `load` gets the file ahead of time; once it is there the
 * component draws like any other, and until then `waiting` shows.
 *
 * Not React's `lazy`, which stops for a moment even when the file is there. React holds back what
 * comes after such a stop: for 300 ms, or for as long as other parts of the page keep changing
 * when there is much of it, like the hundreds of replies in a long chat.
 */
export function apart<P extends object>(get: () => Promise<ComponentType<P>>, waiting: (p: P) => ReactNode = () => null) {
  let Body: ComponentType<P> | undefined
  let loading: Promise<void> | undefined
  const waiters = new Set<() => void>()
  const load = () =>
    (loading ??= get().then(
      (body) => {
        Body = body
        waiters.forEach((draw) => draw())
      },
      (e) => {
        loading = undefined
        throw e
      },
    ))
  const subscribe = (draw: () => void) => {
    waiters.add(draw)
    if (!Body) load().catch(startOver)
    return () => void waiters.delete(draw)
  }
  function Apart(p: P) {
    const B = useSyncExternalStore(subscribe, () => Body)
    return B ? <B {...p} /> : waiting(p)
  }
  return Object.assign(Apart, { load: () => load().catch(() => {}) })
}

/**
 * A file of this build does not load: the server was updated and no longer has it, or it does not
 * answer just now. Opens the page again, with the new build, once the server answers.
 */
async function startOver(e: unknown) {
  console.error(e)
  while (!(await fetch('/', { method: 'HEAD' }).then((r) => r.ok, () => false))) await new Promise((r) => setTimeout(r, 2000))
  const key = 'gx.startedOver'
  if (Date.now() - Number(sessionStorage.getItem(key)) < 30_000) return
  sessionStorage.setItem(key, String(Date.now()))
  location.reload()
}
