/**
 * The HTML of themes and plugins, turned into React elements. It is never put in the page as
 * HTML: only the elements and attributes named here are made, so scripts, event handlers, forms,
 * frames and addresses such as `javascript:` in it come to nothing.
 */
import { createElement, Fragment, useMemo, type CSSProperties, type ReactNode } from 'react'
import { NavLink } from 'react-router-dom'
import type { ServedFiles } from '../api'
import { useOrg } from '../ctx'
import { locale } from '../i18n'
import { DashboardBlock } from '../dashboard/lazy'
import { LookFrame } from './PluginFrame'

const TAGS = new Set(
  ('a abbr article aside b blockquote br caption code dd del details div dl dt em figcaption figure footer h1 h2 h3 h4 h5 h6 header hr i img ins kbd li main mark nav ol p pre s section small span strong sub summary sup table tbody td tfoot th thead time tr u ul').split(' '),
)
const SVG_TAGS = new Set('svg g path circle ellipse rect line polyline polygon defs linearGradient radialGradient stop title'.split(' '))
const ATTRS = new Set('id title lang dir role hidden tabindex alt width height colspan rowspan scope open datetime start'.split(' '))
const SVG_ATTRS = new Set(
  ('id role viewBox width height x y x1 y1 x2 y2 cx cy r rx ry fx fy d points transform fill stroke stroke-width stroke-linecap stroke-linejoin stroke-dasharray stroke-opacity fill-opacity fill-rule clip-rule opacity offset stop-color stop-opacity gradientUnits gradientTransform preserveAspectRatio').split(' '),
)
/** React's names for attributes that are not just lower case. */
const NAMES: Record<string, string> = { tabindex: 'tabIndex', colspan: 'colSpan', rowspan: 'rowSpan', datetime: 'dateTime' }
const EMPTY = new Set(['br', 'hr', 'img'])
const MAX_NODES = 5000

/** What an element without a closing tag, or a value from the panel, stands for. */
type Part = 'gx-page' | 'gx-sidebar' | 'gx-tabbar'

type Node = string | { tag: string; props: Record<string, unknown>; children: Node[]; href?: string }

const camel = (s: string) => s.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())

/** Nothing that loads: addresses are for the CSS file, which the server checks. */
const safeValue = (v: string) => !/url|src|image|\\|@/i.test(v)

function style(el: Element): CSSProperties | undefined {
  const s = (el as HTMLElement).style
  if (!s?.length) return undefined
  const out: Record<string, string> = {}
  for (const name of s) {
    const v = s.getPropertyValue(name)
    if (safeValue(v)) out[name.startsWith('--') ? name : camel(name)] = v
  }
  return out as CSSProperties
}

/** A picture of the theme's plugin, or one in the address itself. */
function picture(src: string, base: string | null): string | null {
  if (/^data:image\//i.test(src.trim())) return src
  if (!base) return null
  const at = new URL(base, location.origin)
  // /api/plugin-files/<plugin>/<version>/
  const root = at.origin + at.pathname.split('/').slice(0, 5).join('/') + '/'
  const url = URL.canParse(src, at) ? new URL(src, at).href : ''
  return url.startsWith(root) ? url : null
}

function link(href: string): string | null {
  if (!URL.canParse(href, location.href)) return null
  const u = new URL(href, location.href)
  if (u.origin === location.origin) return href.trim().startsWith('#') ? href.trim() : u.pathname + u.search + u.hash
  return ['https:', 'http:', 'mailto:'].includes(u.protocol) ? u.href : null
}

function parse(html: string, base: string | null): Node[] {
  const doc = new DOMParser().parseFromString(html, 'text/html')
  let left = MAX_NODES
  const all = (el: Element, svg: boolean): Node[] => [...el.childNodes].flatMap((n) => one(n, svg))
  const one = (n: ChildNode, svg: boolean): Node[] => {
    if (n.nodeType === 3) return [n.textContent ?? '']
    if (n.nodeType !== 1 || left-- <= 0) return []
    const el = n as Element
    const tag = el.localName
    const props: Record<string, unknown> = {}
    if (tag.startsWith('gx-')) {
      for (const a of el.attributes) props[a.name] = a.value
      // They hold nothing. `<gx-page/>` has no end in HTML, so what follows it lands inside.
      return [{ tag, props, children: [] }, ...all(el, svg)]
    }
    const inSvg = svg || tag === 'svg'
    if (!(inSvg ? SVG_TAGS : TAGS).has(tag)) return []
    for (const { name, value } of el.attributes) {
      if (name === 'class') props.className = value
      else if (name.startsWith('aria-') || name.startsWith('data-')) props[name] = value
      else if (inSvg ? SVG_ATTRS.has(name) && (safeValue(value) || /^url\(#[\w-]+\)$/.test(value)) : ATTRS.has(name)) {
        props[NAMES[name] ?? (inSvg ? camel(name) : name)] = name === 'hidden' || name === 'open' ? true : value
      }
    }
    const css = style(el)
    if (css) props.style = css
    let href: string | undefined
    if (tag === 'img') {
      const src = picture(el.getAttribute('src') ?? '', base)
      if (!src) return []
      Object.assign(props, { src, alt: props.alt ?? '' })
    }
    if (tag === 'a') {
      href = link(el.getAttribute('href') ?? '') ?? undefined
      if (el.getAttribute('target') === '_blank') Object.assign(props, { target: '_blank', rel: 'noreferrer' })
    }
    return [{ tag, props, children: EMPTY.has(tag) ? [] : all(el, inSvg), href }]
  }
  return all(doc.body, false)
}

/** Whether a template has an element in it (not just the name in a comment). */
export function holds(html: string | null | undefined, tag: Part): boolean {
  if (!html?.toLowerCase().includes(`<${tag}`)) return false
  const has = (n: Node): boolean => typeof n !== 'string' && (n.tag === tag || n.children.some(has))
  return parse(html, null).some(has)
}

/** `<gx-text of="user.name">` */
function Value({ of }: { of?: unknown }) {
  const { me, org } = useOrg()
  switch (of) {
    case 'user.name':
      return me.name
    case 'org.name':
      return org.name
    case 'date':
      return new Date().toLocaleDateString(locale(), { weekday: 'long', month: 'long', day: 'numeric' })
    default:
      return null
  }
}

export function Template({ files, plugin, parts }: { files: ServedFiles; plugin?: string | null; parts: Partial<Record<Part, ReactNode>> }) {
  const { html, base } = files
  const nodes = useMemo(() => parse(html ?? '', base), [html, base])
  // Each part of the panel is there once.
  const used = new Set<string>()
  const draw = (n: Node, key: number): ReactNode => {
    if (typeof n === 'string') return n
    const { tag, props, children, href } = n
    switch (tag) {
      case 'gx-page':
      case 'gx-sidebar':
      case 'gx-tabbar':
        if (used.has(tag)) return null
        used.add(tag)
        return <Fragment key={tag}>{parts[tag]}</Fragment>
      case 'gx-text':
        return <Value key={key} of={props.of} />
      case 'gx-block':
        return <DashboardBlock key={key} id={String(props.name ?? '')} />
      case 'gx-frame':
        return plugin ? <LookFrame key={key} plugin={plugin} page={String(props.page ?? '')} height={Number(props.height) || undefined} /> : null
    }
    if (tag.startsWith('gx-')) return null
    const inside = children.length ? children.map(draw) : undefined
    if (tag === 'a' && href?.startsWith('/') && !href.startsWith('/api/') && !props.target)
      return (
        <NavLink key={key} to={href} end={href === '/'} {...props}>
          {inside}
        </NavLink>
      )
    return createElement(tag, { ...props, key, ...(href && { href }) }, inside)
  }
  return <>{nodes.map(draw)}</>
}
