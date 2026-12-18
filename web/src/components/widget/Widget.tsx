/**
 * Draws a widget layout (the JSON format in crates/gx-server/src/widgets.rs) the way the
 * Home Screen does, so the panel shows what the person gets on their iPhone, iPad or Mac.
 * The sizing rules follow SwiftUI's: a stack hugs its content unless a spacer or a `grow`
 * child makes it take the room along its direction; bars, charts, dividers and lists
 * take the whole width. The Apple renderer is ios/Shared/Widgets/WidgetRenderer.swift.
 */
import { useEffect, useState, type CSSProperties, type ReactNode } from 'react'
import { ICONS } from './icons'

export type WidgetNode = { type: string; [k: string]: unknown }
export interface WidgetLayout {
  families?: Family[]
  background?: string | { gradient: string[] }
  tint?: string
  link?: string
  body?: WidgetNode
  [family: string]: unknown
}
export type Family = 'small' | 'medium' | 'large' | 'extra_large' | 'circular' | 'rectangular' | 'inline'

/** Sizes in points (iPhone), as the guide gives them to agents. */
export const SIZES: Record<Family, [number, number]> = {
  small: [158, 158], medium: [338, 158], large: [338, 354], extra_large: [715, 354], circular: [76, 76], rectangular: [172, 76], inline: [234, 22],
}
export const HOME_FAMILIES: Family[] = ['small', 'medium', 'large', 'extra_large']
export const LOCK_FAMILIES: Family[] = ['circular', 'rectangular', 'inline']
export const families = (l: WidgetLayout): Family[] => (l.families?.length ? l.families : ['small', 'medium', 'large'])

const COLORS: Record<string, string> = {
  primary: '#FAFAFA', secondary: '#A3A3A3', tertiary: '#6B6B6B', green: '#22C55E', red: '#EF4444', orange: '#F97316', yellow: '#EAB308',
  blue: '#3B82F6', purple: '#A855F7', pink: '#EC4899', teal: '#14B8A6',
}
const STYLES: Record<string, [number, number]> = {
  caption: [11, 400], footnote: [12.5, 400], body: [14, 400], headline: [15, 600], title: [22, 600], large: [36, 500], number: [44, 500],
}
const WEIGHTS: Record<string, number> = { regular: 400, medium: 500, semibold: 600, bold: 700 }
const BIND = /\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}/g
const WHOLE = /^\s*\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}\s*$/

type Scope = Record<string, unknown>

export function lookup(data: unknown, path: string): unknown {
  let v = data
  for (const part of path.split('.')) {
    if (Array.isArray(v)) v = /^\d+$/.test(part) ? v[Number(part)] : undefined
    else if (v && typeof v === 'object') v = (v as Scope)[part]
    else return undefined
  }
  return v
}

function textOf(v: unknown): string {
  if (v === undefined || v === null) return ''
  if (typeof v === 'object') return JSON.stringify(v)
  return String(v)
}

/** A value with its bindings filled in; a string that is one binding keeps the value's type. */
export function resolve(v: unknown, scope: Scope): unknown {
  if (typeof v !== 'string') return v
  const whole = WHOLE.exec(v)
  if (whole) return lookup(scope, whole[1])
  return v.replace(BIND, (_, p: string) => textOf(lookup(scope, p)))
}

const truthy = (v: unknown) => !(v === undefined || v === null || v === false || v === 0 || v === '' || (Array.isArray(v) && v.length === 0))
const num = (v: unknown, d = 0) => (typeof v === 'number' && Number.isFinite(v) ? v : typeof v === 'string' && v.trim() !== '' && Number.isFinite(Number(v)) ? Number(v) : d)

const isSpacer = (n: WidgetNode) => n.type === 'spacer' && n.size === undefined
const flexible = (n: WidgetNode) => isSpacer(n) || n.grow === true
const kids = (n: WidgetNode) => (Array.isArray(n.children) ? (n.children as WidgetNode[]) : [])
/** Takes the whole width. */
function wide(n: WidgetNode): boolean {
  if (['progress', 'chart', 'divider', 'list'].includes(n.type)) return true
  if (n.type === 'hstack') return kids(n).some((c) => flexible(c) || wide(c))
  if (n.type === 'vstack' || n.type === 'zstack') return kids(n).some(wide)
  return false
}
/** Takes the whole height. */
function tall(n: WidgetNode): boolean {
  if (n.type === 'vstack') return kids(n).some((c) => flexible(c) || tall(c))
  if (n.type === 'hstack' || n.type === 'zstack') return kids(n).some(tall)
  return false
}

interface Ctx {
  tint?: string
  mono: boolean
}

function color(c: unknown, scope: Scope, ctx: Ctx, fallback = 'primary'): string {
  const v = textOf(resolve(c ?? fallback, scope)) || fallback
  if (ctx.mono) return v === 'secondary' ? 'rgba(255,255,255,.7)' : v === 'tertiary' ? 'rgba(255,255,255,.5)' : '#fff'
  if (v === 'accent') return ctx.tint ?? COLORS.primary
  if (/^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(v)) return v
  return COLORS[v] ?? COLORS.primary
}

/** Flex rules for a child in a stack going along `axis`. */
function childStyle(n: WidgetNode, axis: 'row' | 'col' | 'z'): CSSProperties {
  if (axis === 'z') return { gridArea: '1 / 1' }
  const along = axis === 'col' ? flexible(n) || tall(n) : flexible(n) || wide(n)
  const across = axis === 'col' ? wide(n) : tall(n)
  const s: CSSProperties = { minWidth: 0, minHeight: 0 }
  if (along) s.flex = '1 1 0'
  else s.flexShrink = n.type === 'text' || n.type === 'date' ? 1 : 0
  if (across) s.alignSelf = 'stretch'
  return s
}

function Node({ n, scope, ctx, axis }: { n: WidgetNode; scope: Scope; ctx: Ctx; axis: 'row' | 'col' | 'z' | 'root' }) {
  if (n.if !== undefined && !truthy(resolve(n.if, scope))) return null
  const stack = ['vstack', 'hstack', 'zstack'].includes(n.type)
  // The top node fills the widget; a single node that is not a stack is centred in it.
  const style: CSSProperties =
    axis === 'root' ? { width: '100%', height: '100%', minWidth: 0, minHeight: 0, ...(stack ? {} : { alignItems: 'center', justifyContent: 'center' }) } : childStyle(n, axis)
  const pad = num(n.padding)
  const bg = n.background !== undefined ? color(n.background, scope, ctx) : undefined
  const inner = <Inner n={n} scope={scope} ctx={ctx} fill={axis === 'root'} />
  if (!pad && !bg) return <Slot style={style}>{inner}</Slot>
  return (
    <div style={{ ...style, display: 'flex', flexDirection: 'column', padding: pad, background: bg, borderRadius: num(n.radius) }}>
      {inner}
    </div>
  )
}

/** A stack's child: the wrapper carries the flex rules, the node fills it. */
function Slot({ style, children }: { style: CSSProperties; children: ReactNode }) {
  return <div style={{ ...style, display: 'flex', flexDirection: 'column' }}>{children}</div>
}

const ALIGN: Record<string, string> = { start: 'flex-start', center: 'center', end: 'flex-end' }

function Inner({ n, scope, ctx, fill }: { n: WidgetNode; scope: Scope; ctx: Ctx; fill: boolean }) {
  const s = (k: string) => resolve(n[k], scope)
  switch (n.type) {
    case 'vstack':
    case 'hstack':
    case 'zstack': {
      const axis = n.type === 'vstack' ? 'col' : n.type === 'hstack' ? 'row' : 'z'
      const align = ALIGN[String(n.align ?? (axis === 'col' ? 'start' : 'center'))] ?? 'flex-start'
      const box: CSSProperties =
        axis === 'z'
          ? { display: 'grid', placeItems: align, flex: 1 }
          : { display: 'flex', flexDirection: axis === 'col' ? 'column' : 'row', alignItems: align, gap: num(n.spacing, 8), flex: 1, minWidth: 0, minHeight: 0 }
      if (fill) Object.assign(box, { width: '100%', height: '100%', overflow: 'hidden' })
      return (
        <div style={box}>
          {kids(n).map((c, i) => (
            <Node key={i} n={c} scope={scope} ctx={ctx} axis={axis} />
          ))}
        </div>
      )
    }
    case 'text':
      return <Text n={n} scope={scope} ctx={ctx} text={textOf(s('text'))} />
    case 'date':
      return <DateText n={n} scope={scope} ctx={ctx} />
    case 'icon': {
      const Icon = ICONS[textOf(s('name'))] ?? ICONS.info
      return <Icon size={num(n.size, 16)} color={color(n.color, scope, ctx)} strokeWidth={2} style={{ flexShrink: 0 }} />
    }
    case 'spacer':
      return n.size !== undefined ? <div style={{ width: num(n.size), height: num(n.size), flexShrink: 0 }} /> : <div style={{ flex: 1 }} />
    case 'divider':
      return <div style={{ height: 1, alignSelf: 'stretch', background: n.color ? color(n.color, scope, ctx) : 'rgba(255,255,255,.13)' }} />
    case 'progress': {
      const f = fraction(n, scope)
      return (
        <div style={{ height: 4, borderRadius: 2, background: ctx.mono ? 'rgba(255,255,255,.25)' : 'rgba(255,255,255,.12)', overflow: 'hidden', alignSelf: 'stretch' }}>
          <div style={{ width: `${f * 100}%`, height: '100%', borderRadius: 2, background: color(n.color, scope, ctx, 'accent') }} />
        </div>
      )
    }
    case 'gauge':
      return <Gauge n={n} scope={scope} ctx={ctx} />
    case 'chart':
      return <Chart n={n} scope={scope} ctx={ctx} />
    case 'list': {
      const items = s('items')
      const list = Array.isArray(items) ? items.slice(0, num(n.max, 5)) : []
      return (
        <div style={{ display: 'flex', flexDirection: 'column', gap: num(n.spacing, 6), alignSelf: 'stretch', minWidth: 0 }}>
          {list.map((item, i) => (
            <Node key={i} n={n.item as WidgetNode} scope={{ ...scope, item, index: i + 1 }} ctx={ctx} axis="col" />
          ))}
        </div>
      )
    }
  }
  return null
}

function fraction(n: WidgetNode, scope: Scope) {
  const v = num(resolve(n.value, scope))
  const lo = num(n.min, 0)
  const hi = num(n.max, 1)
  return hi === lo ? 0 : Math.min(1, Math.max(0, (v - lo) / (hi - lo)))
}

function textStyle(n: WidgetNode, scope: Scope, ctx: Ctx): CSSProperties {
  const [size, weight] = STYLES[String(n.style ?? 'body')] ?? STYLES.body
  const fontSize = n.size !== undefined ? num(n.size) : size
  const number = n.style === 'number'
  const lines = num(n.lines, 0)
  const s: CSSProperties = {
    fontSize, fontWeight: n.weight ? WEIGHTS[String(n.weight)] ?? weight : weight, color: color(n.color, scope, ctx),
    fontFamily: n.mono ? 'var(--font-mono, ui-monospace)' : undefined, fontVariantNumeric: number || n.mono ? 'tabular-nums' : undefined,
    letterSpacing: fontSize >= 22 ? '-0.02em' : undefined, lineHeight: 'normal', textAlign: (ALIGN[String(n.align)] ? String(n.align) : undefined) as CSSProperties['textAlign'],
    overflow: 'hidden', minWidth: 0, maxWidth: '100%',
  }
  if (lines === 1) Object.assign(s, { whiteSpace: 'nowrap', textOverflow: 'ellipsis' })
  else if (lines > 1) Object.assign(s, { display: '-webkit-box', WebkitLineClamp: lines, WebkitBoxOrient: 'vertical' })
  return s
}

function Text({ n, scope, ctx, text }: { n: WidgetNode; scope: Scope; ctx: Ctx; text: string }) {
  return <span style={textStyle(n, scope, ctx)}>{text}</span>
}

function useNow(every: number | null) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!every) return
    const id = setInterval(() => setNow(Date.now()), every)
    return () => clearInterval(id)
  }, [every])
  return now
}

export function formatDate(at: Date, format: string, now: number): string {
  if (Number.isNaN(at.getTime())) return ''
  const diff = at.getTime() - now
  switch (format) {
    case 'timer': {
      const s = Math.floor(Math.abs(diff) / 1000)
      const h = Math.floor(s / 3600)
      const mm = String(Math.floor((s % 3600) / 60)).padStart(2, '0')
      const ss = String(s % 60).padStart(2, '0')
      return h ? `${h}:${mm}:${ss}` : `${Math.floor(s / 60)}:${ss}`
    }
    case 'time':
      return at.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
    case 'date':
      return at.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
    case 'datetime':
      return at.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })
    default: {
      const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' })
      const a = Math.abs(diff) / 1000
      const [v, u]: [number, Intl.RelativeTimeFormatUnit] =
        a < 60 ? [diff / 1000, 'second'] : a < 3600 ? [diff / 60000, 'minute'] : a < 86400 ? [diff / 3600000, 'hour'] : [diff / 86400000, 'day']
      return rtf.format(Math.round(v), u)
    }
  }
}

function DateText({ n, scope, ctx }: { n: WidgetNode; scope: Scope; ctx: Ctx }) {
  const format = String(n.format ?? 'relative')
  const now = useNow(format === 'timer' ? 1000 : format === 'relative' ? 30000 : null)
  const at = new Date(textOf(resolve(n.at, scope)))
  return <Text n={n} scope={scope} ctx={ctx} text={formatDate(at, format, now)} />
}

function Gauge({ n, scope, ctx }: { n: WidgetNode; scope: Scope; ctx: Ctx }) {
  const size = num(n.size, 56)
  const f = fraction(n, scope)
  const sw = Math.max(4, Math.round(size / 10))
  const r = (size - sw) / 2
  const c = 2 * Math.PI * r
  const label = textOf(resolve(n.label ?? '', scope))
  return (
    <div style={{ position: 'relative', width: size, height: size, flexShrink: 0 }}>
      <svg width={size} height={size} style={{ transform: 'rotate(-90deg)' }}>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke={ctx.mono ? 'rgba(255,255,255,.25)' : 'rgba(255,255,255,.14)'} strokeWidth={sw} />
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke={color(n.color, scope, ctx, 'accent')} strokeWidth={sw} strokeLinecap="round" strokeDasharray={`${f * c} ${c}`} />
      </svg>
      {label && (
        <span style={{ position: 'absolute', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: Math.max(10, Math.round(size * 0.24)), fontWeight: 600, color: ctx.mono ? '#fff' : COLORS.primary }}>
          {label}
        </span>
      )}
    </div>
  )
}

function Chart({ n, scope, ctx }: { n: WidgetNode; scope: Scope; ctx: Ctx }) {
  const raw = resolve(n.values, scope)
  const values = Array.isArray(raw) ? raw.map((v) => num(v, NaN)).filter(Number.isFinite) : []
  const h = num(n.height, 40)
  const c = color(n.color, scope, ctx, 'accent')
  if (values.length === 0) return <div style={{ height: h, alignSelf: 'stretch' }} />
  const lo = Math.min(...values)
  const span = Math.max(...values) - lo || 1
  const W = 100
  if (n.kind === 'bar') {
    return (
      <div style={{ display: 'flex', alignItems: 'flex-end', gap: 2, height: h, alignSelf: 'stretch' }}>
        {values.map((v, i) => (
          <div key={i} style={{ flex: 1, height: `${Math.max(4, ((v - lo) / span) * 100)}%`, background: c, borderRadius: 1.5 }} />
        ))}
      </div>
    )
  }
  const pts = values.map((v, i) => `${(i / Math.max(1, values.length - 1)) * W},${h - 2 - ((v - lo) / span) * (h - 4)}`).join(' ')
  return (
    <svg viewBox={`0 0 ${W} ${h}`} preserveAspectRatio="none" style={{ height: h, width: '100%', alignSelf: 'stretch', overflow: 'visible' }}>
      <polyline points={pts} fill="none" stroke={c} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
    </svg>
  )
}

function background(l: WidgetLayout): string {
  const bg = l.background
  if (typeof bg === 'string') return COLORS[bg] ?? bg
  if (bg && Array.isArray(bg.gradient) && bg.gradient.length >= 2) return `linear-gradient(180deg, ${bg.gradient.join(', ')})`
  return '#161616'
}

/** One widget in one size, at its real size in points (scale it with `scale`). */
export function WidgetView({ layout, data, family, scale = 1, className }: { layout: WidgetLayout; data: unknown; family: Family; scale?: number; className?: string }) {
  const [w, h] = SIZES[family]
  const body = (layout[family] as WidgetNode | undefined) ?? layout.body
  const mono = LOCK_FAMILIES.includes(family)
  const ctx: Ctx = { tint: typeof layout.tint === 'string' ? layout.tint : undefined, mono }
  const scope = (data && typeof data === 'object' ? data : {}) as Scope
  const box: CSSProperties =
    family === 'inline'
      ? { width: w, height: h, display: 'flex', alignItems: 'center', color: '#fff' }
      : family === 'circular'
        ? { width: w, height: h, borderRadius: '50%', background: 'rgba(255,255,255,.14)', display: 'flex', alignItems: 'center', justifyContent: 'center', padding: 4 }
        : family === 'rectangular'
          ? { width: w, height: h, borderRadius: 12, background: 'rgba(255,255,255,.14)', padding: 8, display: 'flex' }
          : { width: w, height: h, borderRadius: 22, background: background(layout), padding: 16, display: 'flex' }
  return (
    <div className={className} style={{ width: w * scale, height: h * scale, flexShrink: 0 }}>
      <div style={{ ...box, overflow: 'hidden', color: COLORS.primary, transform: scale === 1 ? undefined : `scale(${scale})`, transformOrigin: 'top left', fontFamily: 'Geist, var(--font-sans, system-ui)' }}>
        {body ? <Node n={body} scope={scope} ctx={ctx} axis="root" /> : null}
      </div>
    </div>
  )
}
