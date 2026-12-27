/** The browser's extension API: Firefox's `browser`, Chrome's `chrome`. Both answer with promises. */
export const api: typeof chrome = (globalThis as { browser?: typeof chrome }).browser ?? chrome

export const isFirefox = api.runtime.getURL('').startsWith('moz-extension:')

/** Kept across restarts. */
export interface Saved {
  server?: string
  token?: string
  /** The organization agents reach this browser from: the one open in the side panel. */
  org?: string
  /** Whether agents may use this browser at all. */
  access?: boolean
  /** What the person answered for a site, by `host[:port]`. */
  sites?: Record<string, 'always' | 'never'>
}
export const load = () => api.storage.local.get(null) as Promise<Saved>
export const save = (s: Partial<Saved>) => api.storage.local.set(s)

/** Something picked on a page, waiting for an open chat. */
export interface Clip {
  kind: 'page' | 'selection'
  title: string
  url: string
  text: string
}

/** An agent waiting to hear whether it may use a site. */
export interface Ask {
  id: number
  agent: string
  host: string
  /** The match pattern the browser has to grant. */
  pattern: string
}
export type Answer = 'once' | 'always' | 'never'

export type ToBackground = { type: 'state' } | { type: 'answer'; id: number; answer: Answer } | { type: 'signOut' }
export interface State {
  type: 'state'
  asks: Ask[]
  connected: boolean
}

/** The match pattern for a page's site. Patterns have no ports: they cover all of them. */
export function pattern(url: string): string | null {
  const u = URL.canParse(url) ? new URL(url) : null
  return u && /^https?:$/.test(u.protocol) ? `${u.protocol}//${u.hostname}/*` : null
}
export const ALL = '<all_urls>'
export const granted = (origin: string) => api.permissions.contains({ origins: [origin] })

/** Base64url without padding. */
export const b64 = (b: ArrayBuffer | Uint8Array) => btoa(String.fromCharCode(...new Uint8Array(b as ArrayBuffer))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')

/** "Chrome on Linux": how the server and agents name this browser. */
export function browserName() {
  const ua = navigator.userAgent
  const kind = isFirefox ? 'Firefox' : /Edg\//.test(ua) ? 'Edge' : /OPR\//.test(ua) ? 'Opera' : 'Chrome'
  const os = /Windows/.test(ua) ? 'Windows' : /Mac OS/.test(ua) ? 'macOS' : /CrOS/.test(ua) ? 'ChromeOS' : 'Linux'
  return `${kind} on ${os}`
}
