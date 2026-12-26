/**
 * How the panel looks: the theme someone picked and what plugins change (`GET /api/orgs/{org}/look`,
 * crates/gx-server/src/looks.rs). CSS goes in the page as it is; the server let it load nothing from
 * elsewhere. HTML is a template that goes around the panel or a page (`template.tsx`).
 */
import { useQuery } from '@tanstack/react-query'
import { useEffect, useState, useSyncExternalStore, type ReactNode } from 'react'
import { matchPath, useLocation } from 'react-router-dom'
import { api, type PanelLook, type ServedFiles, type ServedLook } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { Template, holds } from './template'

const NONE: PanelLook = { theme: null, changes: [], pages: [] }

/** The page where themes are picked keeps its own HTML, so that there is always a way back. */
const FIXED = '/themes/*'

// ---- The way out of a theme that hides everything: `?theme=off` on any address, for this tab. ----

const OFF = 'gx.look.off'
const asked = new URLSearchParams(location.search).get('theme')
if (asked === 'off') sessionStorage.setItem(OFF, '1')
if (asked === 'on') sessionStorage.removeItem(OFF)
const off = sessionStorage.getItem(OFF) === '1'

// ---- The preview of the theme editor: this panel in a frame, with the theme being written. ----

const DRAFT = 'gx.look.draft'
/** The name of the preview's frame. */
export const PREVIEW = 'gx-theme-preview'
export const isPreview = window.parent !== window && window.name === PREVIEW

/** Shows a theme being written in the preview; null when the editor closes. */
export function setDraft(look: ServedLook | null) {
  if (look) sessionStorage.setItem(DRAFT, JSON.stringify(look))
  else sessionStorage.removeItem(DRAFT)
}

const onDraft = (draw: () => void) => {
  window.addEventListener('storage', draw)
  return () => window.removeEventListener('storage', draw)
}

function parsed<T>(s: string | null): T | null {
  try {
    return s ? (JSON.parse(s) as T) : null
  } catch {
    return null
  }
}

// ---- What to show ----

const LAST = 'gx.look'

/** The look of the last visit, so that the panel does not change its colours while it opens. */
function last(org: string | null): PanelLook | undefined {
  const v = parsed<{ org: string; look: PanelLook }>(localStorage.getItem(LAST))
  return v && (org === null || v.org === org) ? v.look : undefined
}

export const lookKey = (org: string) => ['look', org]

export function useLook(): PanelLook {
  const { org } = useOrg()
  const q = useQuery({
    queryKey: lookKey(org.id),
    queryFn: async () => {
      const look = await api<PanelLook>(`/api/orgs/${org.id}/look`)
      try {
        localStorage.setItem(LAST, JSON.stringify({ org: org.id, look }))
      } catch {
        // Too large to keep.
        localStorage.removeItem(LAST)
      }
      return look
    },
    initialData: () => last(org.id),
    initialDataUpdatedAt: 0,
    staleTime: 60_000,
  })
  const draft = useSyncExternalStore(onDraft, () => (isPreview ? sessionStorage.getItem(DRAFT) : null))
  const [theme, setTheme] = useState<ServedLook | null>(null)
  useEffect(() => setTheme(parsed<ServedLook>(draft)), [draft])
  const look = q.data ?? NONE
  if (off && !isPreview) return { ...NONE, pages: look.pages }
  return isPreview ? { ...look, theme } : look
}

/** Plugins' changes in order, then the theme, which has the last word. */
const layers = (look: PanelLook) => (look.theme ? [...look.changes, look.theme] : look.changes)

const matches = (path: string, at: string) => !!matchPath({ path, end: true }, at)

/** The CSS and HTML of a look for the page at an address; for HTML the closest path counts. */
function forPage(look: ServedLook, at: string) {
  const found = look.pages.filter((p) => matches(p.path, at))
  const exact = (p: { path: string }) => (p.path.endsWith('*') ? 2 : 0) + (p.path.includes(':') ? 1 : 0)
  const html: ServedFiles | undefined = [...found].sort((a, b) => exact(a) - exact(b)).find((p) => p.html)
  return { css: found.flatMap((p) => (p.css ? [p.css] : [])), html }
}

/** Told when the colours may have changed (frames of plugins follow them). */
const colorsChanged = new Set<() => void>()
export function onColors(f: () => void) {
  colorsChanged.add(f)
  return () => void colorsChanged.delete(f)
}

function Styles({ css }: { css: string[] }) {
  const all = css.join('\n')
  useEffect(() => {
    const tell = () => {
      const bg = getComputedStyle(document.documentElement).getPropertyValue('--color-bg').trim()
      document.querySelector('meta[name="theme-color"]')?.setAttribute('content', bg || '#0a0a0a')
      colorsChanged.forEach((f) => f())
    }
    tell()
    const light = matchMedia('(prefers-color-scheme: light)')
    light.addEventListener('change', tell)
    return () => light.removeEventListener('change', tell)
  }, [all])
  return all ? <style data-gx-look>{all}</style> : null
}

/** The CSS of the last visit, while the panel finds out who is signed in. */
export function LastStyles() {
  const [css] = useState(() => {
    const look = off ? undefined : last(localStorage.getItem('gx.org'))
    return look ? layers(look).flatMap((l) => (l.css ? [l.css] : [])) : []
  })
  return <Styles css={css} />
}

/** The CSS of the theme and plugins for where the person is. */
export function LookStyles() {
  const look = useLook()
  const { pathname } = useLocation()
  return <Styles css={layers(look).flatMap((l) => [...(l.css ? [l.css] : []), ...forPage(l, pathname).css])} />
}

/** The whole panel in the HTML plugins and the theme have for it, or as it is. */
export function LookLayout({ sidebar, page, tabbar }: { sidebar: ReactNode; page: ReactNode; tabbar: ReactNode }) {
  const look = useLook()
  const { pathname } = useLocation()
  // Only one can lay out the panel: the theme, else the first plugin.
  const by = [...layers(look)].reverse().find((l) => holds(l.html, 'gx-page'))
  if (!by || matches(FIXED, pathname))
    return (
      <>
        {sidebar}
        {page}
        {tabbar}
      </>
    )
  return <Template files={by} plugin={by.plugin} parts={{ 'gx-page': page, 'gx-sidebar': sidebar, 'gx-tabbar': tabbar }} />
}

/** A page in the HTML plugins and the theme have for it. The theme's goes around the plugins'. */
export function LookPage({ children }: { children: ReactNode }) {
  const look = useLook()
  const { pathname } = useLocation()
  if (matches(FIXED, pathname)) return children
  let page = children
  for (const l of layers(look)) {
    const { html } = forPage(l, pathname)
    if (!html) continue
    const around = holds(html.html, 'gx-page')
    page = (
      <div data-gx="page-html" className={around ? 'flex h-full min-h-0 flex-col' : 'h-full overflow-y-auto'}>
        <Template files={html} plugin={l.plugin} parts={{ 'gx-page': <div className="min-h-0 min-w-0 flex-1 overflow-hidden">{page}</div> }} />
      </div>
    )
  }
  return page
}

/** Says that themes are off in this tab, with the way to turn them on. */
export function LookOff() {
  if (!off || isPreview) return null
  return (
    <div role="status" className="fixed bottom-4 left-1/2 z-40 flex -translate-x-1/2 items-center gap-4 rounded-ui border border-line-strong bg-surface px-4 py-2.5 text-[13px] whitespace-nowrap shadow-xl">
      {t('themes.off')}
      <button type="button" className="hit cursor-pointer font-medium underline underline-offset-4" onClick={() => location.assign(`${location.pathname}?theme=on`)}>
        {t('themes.turnOn')}
      </button>
    </div>
  )
}
