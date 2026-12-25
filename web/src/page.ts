import type { ComponentType } from 'react'
import { matchPath } from 'react-router-dom'
import { apart } from './apart'

const pages: { load: () => Promise<void> }[] = []

/**
 * A page in a file of its own, so that the panel opens without waiting for all of them.
 * The page at the address being opened starts loading here, next to the first requests.
 */
export function page(path: string, get: () => Promise<{ default: ComponentType }>) {
  const Page = apart(() => get().then((m) => m.default))
  pages.push(Page)
  if (matchPath(path, location.pathname)) Page.load()
  return Page
}

/** Loads the other pages while nothing else goes on: they open at once then, also after the server was updated. */
export function loadPages() {
  const idle = window.requestIdleCallback ?? ((f: () => void) => setTimeout(f, 200))
  const next = (i: number) => i < pages.length && idle(() => pages[i].load().then(() => next(i + 1)))
  const wait = setTimeout(() => next(0), 1500)
  return () => clearTimeout(wait)
}
