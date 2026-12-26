/** What is drawn on the canvas of a model rule: its nodes, their outputs, and the wires between them. */
import { BaseEdge, EdgeToolbar, getBezierPath, Handle, Position, type ConnectionLineComponentProps, type Edge, type EdgeProps, type Node, type NodeProps } from '@xyflow/react'
import { MessageSquare, Plus, Signpost, Split, Trash2 } from 'lucide-react'
import { createContext, useContext, type ReactNode } from 'react'
import type { Provider, ProviderUsage, RuleEdge, RuleGraph, RuleNode, RuleNodeKind } from '../api'
import { shortLimits } from '../components/ProviderLimits'
import { cx } from '../components/ui'
import { t } from '../i18n'
import { portColor, tintOf } from './colors'
import { leadOf, nodeOf, ports, route, share, size, wireOf, type Problem } from './graph'

export type FlowNode = Node<{ n: RuleNode }, 'rule'>
export type FlowEdge = Edge<{ wire: RuleEdge; lane: number; width: number; dim: boolean }, 'wire'>

export interface Canvas {
  g: RuleGraph
  providers: Provider[]
  loads: Map<string, NonNullable<ProviderUsage['load']>>
  problems: Map<string, Problem>
  reached: Set<string>
  readOnly: boolean
  /** The wire under the mouse. */
  hot: string | null
  setHot: (id: string | null) => void
  /** Choose what comes after an output. */
  extend: (from: string, port: string) => void
  /** Choose what goes into a wire. */
  open: (wire: RuleEdge) => void
  cut: (wire: RuleEdge) => void
}

export const CanvasContext = createContext<Canvas | null>(null)
const useCanvas = () => useContext(CanvasContext)!

const percent = (part: number) => `${Math.round(part * 100)}%`

/** What an output is called on the canvas. */
export function portLabel(n: RuleNodeKind, port: string) {
  if (n.type === 'split') return percent(share(n.weights, Number(port)))
  if (n.type === 'router') return port === 'else' ? t('rules.else') : n.routes[Number(port)]?.name.trim() || t('rules.route', { n: Number(port) + 1 })
  return port === 'fail' ? t('rules.fail') : port === 'limit' ? t('rules.limit') : ''
}

export function nodeLabel(n: RuleNodeKind, providers: { id: string; name: string }[]) {
  if (n.type === 'start') return t('rules.start')
  if (n.type === 'split') return t('rules.split')
  if (n.type === 'router') return [t('rules.router'), n.model].filter(Boolean).join(' · ')
  return [n.model || t('rules.noModel'), providers.find((p) => p.id === n.credential_id)?.name].filter(Boolean).join(' · ')
}

/** The square at the start of a node: a provider's first letter in its colour, or what the node does. */
export function Tile({ n, providers, small }: { n: RuleNodeKind; providers: Provider[]; small?: boolean }) {
  const provider = n.type === 'model' ? providers.find((p) => p.id === n.credential_id) : undefined
  const tint = n.type === 'model' ? tintOf(providers, n.credential_id) : n.type === 'start' ? 'var(--color-ink)' : 'var(--color-run)'
  const icon = small ? 14 : 18
  return (
    <span
      aria-hidden
      className={cx('flex shrink-0 items-center justify-center font-semibold', small ? 'size-7 rounded-[7px] text-[12px]' : 'size-10 rounded-[10px] text-[16px]', n.type === 'start' && 'rounded-full bg-ink text-on-ink')}
      style={n.type === 'start' ? undefined : { color: tint, background: `color-mix(in srgb, ${tint} 16%, transparent)`, boxShadow: `inset 0 0 0 1px color-mix(in srgb, ${tint} 34%, transparent)` }}
    >
      {n.type === 'start' ? <MessageSquare size={icon} /> : n.type === 'split' ? <Split size={icon} className="rotate-90" /> : n.type === 'router' ? <Signpost size={icon} /> : (provider ? [...provider.name.trim()][0]?.toUpperCase() : '?')}
    </span>
  )
}

/** A provider's calls under way, as a small pulse. */
export function Pulse({ load }: { load?: Canvas['loads'] extends Map<string, infer L> ? L : never }) {
  if (!load || load.running + load.waiting === 0) return null
  return (
    <span className="flex shrink-0 items-center gap-1.5 font-mono text-[11px] text-fg-2" title={`${t('usage.running')} ${load.running} · ${t('usage.waiting')} ${load.waiting}`}>
      <span aria-hidden className={cx('size-1.5 animate-pulse rounded-full', load.waiting ? 'bg-warn' : 'bg-ok')} />
      {load.running}
      {load.waiting > 0 && <span className="text-warn">+{load.waiting}</span>}
    </span>
  )
}

function Card({ n }: { n: RuleNode }) {
  const c = useCanvas()
  if (n.type !== 'model')
    return (
      <span className="min-w-0">
        <span className="block truncate text-[14px] font-medium">{t(`rules.${n.type}`)}</span>
        <span className={cx('block truncate text-[11.5px] text-fg-3', n.type === 'router' && 'font-mono')}>{n.type === 'router' ? n.model || t('rules.noModel') : t(n.type === 'start' ? 'rules.startSub' : 'rules.splitSub')}</span>
      </span>
    )
  const provider = c.providers.find((p) => p.id === n.credential_id)
  const limits = provider ? shortLimits(provider.limits) : []
  return (
    <span className="min-w-0 flex-1">
      <span className={cx('block truncate font-mono text-[13px]', !n.model && 'text-fg-3')}>{n.model || t('rules.noModel')}</span>
      <span className="block truncate text-[12px] text-fg-2">{provider?.name ?? t('rules.noProvider')}</span>
      <span className="mt-0.5 flex items-center justify-between gap-2 text-[11px] text-fg-3">
        <span className="truncate">{limits.join(' · ') || t('rules.noLimits')}</span>
        <Pulse load={c.loads.get(n.credential_id)} />
      </span>
    </span>
  )
}

function RuleNodeView({ data: { n }, selected }: NodeProps<FlowNode>) {
  const c = useCanvas()
  const s = size(n)
  const problem = c.problems.get(n.id)
  const alone = !c.reached.has(n.id)
  return (
    <div className={cx('rule-node relative flex h-full w-full items-center gap-3', n.type === 'start' ? 'rounded-l-[30px] rounded-r-card pr-3 pl-2.5' : 'rounded-card pr-4 pl-3.5', selected && 'is-selected', problem && 'is-wrong')}>
      <span className={cx('flex w-full min-w-0 items-center gap-3 transition-opacity', alone && 'opacity-55')}>
        <Tile n={n} providers={c.providers} />
        <Card n={n} />
      </span>
      {n.type !== 'start' && <Handle type="target" position={Position.Left} isConnectable={!c.readOnly} className="rule-in" />}
      {ports(n).map((p) => (
        <Output key={p.id} n={n} port={p.id} y={p.y} right={s.w} />
      ))}
      {(problem || alone) && (
        <span className={cx('absolute top-full left-1 mt-1.5 text-[11.5px] whitespace-nowrap', problem ? 'text-err' : 'text-fg-3')}>{t(problem ? `rules.problem.${problem}` : 'rules.alone')}</span>
      )}
    </div>
  )
}

/** An output: its port, its name on the wire, and while no wire leaves it a button for what comes next. */
function Output({ n, port, y, right }: { n: RuleNode; port: string; y: number; right: number }) {
  const c = useCanvas()
  const wired = !!wireOf(c.g, n.id, port)
  const color = portColor(port)
  const label = portLabel(n, port)
  return (
    <>
      <div className="rule-stub pointer-events-none absolute flex -translate-y-1/2 items-center" style={{ left: right, top: y, color }}>
        {!wired && <span className="rule-lead absolute inset-x-0 h-px bg-current opacity-60" />}
        {label && (
          <Label className={cx('ml-4', n.type === 'router' && 'max-w-24 truncate')} title={n.type === 'router' ? label : undefined}>
            {label}
          </Label>
        )}
        {!wired && !c.readOnly && (
          <button
            type="button"
            title={t('rules.next')}
            aria-label={`${nodeLabel(n, c.providers)}${label && `, ${label}`}: ${t('rules.next')}`}
            onClick={(e) => {
              e.stopPropagation()
              c.extend(n.id, port)
            }}
            className={cx('rule-lead nodrag nopan hit pointer-events-auto relative flex size-[22px] cursor-pointer items-center justify-center rounded-[7px] border border-line-strong bg-raised text-fg-2 transition-colors hover:border-current hover:text-fg', label ? 'ml-2.5' : 'ml-6')}
          >
            <Plus size={13} />
          </button>
        )}
      </div>
      <Handle type="source" id={port} position={Position.Right} isConnectable={!c.readOnly} className="rule-out" style={{ top: y, color }} />
    </>
  )
}

function Label({ children, className, title }: { children: ReactNode; className?: string; title?: string }) {
  return <span title={title} className={cx('relative rounded-full border border-current/35 bg-bg px-[7px] text-[11px] leading-[18px] font-medium whitespace-nowrap', className)}>{children}</span>
}

function Wire({ id, data, sourceX, sourceY, targetX, targetY, selected }: EdgeProps<FlowEdge>) {
  const c = useCanvas()
  const { wire, lane, width, dim } = data!
  const { d, x, y } = route(sourceX, sourceY, targetX, targetY, lane, leadOf(nodeOf(c.g, wire.from) ?? { type: 'start' }))
  const color = portColor(wire.port)
  const lit = selected || c.hot === id
  return (
    <>
      <path d={d} fill="none" stroke={color} strokeWidth={width + 7} strokeLinecap="round" className="pointer-events-none transition-opacity" opacity={lit ? 0.2 : 0} />
      <BaseEdge id={id} path={d} interactionWidth={24} style={{ stroke: color, strokeWidth: width, opacity: lit ? 1 : dim ? 0.3 : 0.75 }} className={cx('transition-opacity', selected && 'rule-flow')} />
      {/* Above the wire: a click meant to pick it must not land on a button that has just come up. */}
      <EdgeToolbar edgeId={id} x={x} y={y} alignY="bottom" isVisible={lit && !c.readOnly}>
        {/* The wire must not be picked by these clicks too: that closes what they have just opened. */}
        <div className="nodrag nopan pb-3" onClick={(e) => e.stopPropagation()} onMouseEnter={() => c.setHot(id)} onMouseLeave={() => c.setHot(null)}>
          <div className="flex overflow-hidden rounded-[8px] border border-line-strong bg-raised shadow-lg">
            <button type="button" title={t('rules.insert')} aria-label={t('rules.insert')} onClick={() => c.open(wire)} className="flex size-7 cursor-pointer items-center justify-center text-fg-2 hover:bg-line hover:text-fg pointer-coarse:size-10">
              <Plus size={14} />
            </button>
            <button type="button" title={t('rules.cut')} aria-label={t('rules.cut')} onClick={() => c.cut(wire)} className="flex size-7 cursor-pointer items-center justify-center border-l border-line-strong text-fg-2 hover:bg-line hover:text-err pointer-coarse:size-10">
              <Trash2 size={13} />
            </button>
          </div>
        </div>
      </EdgeToolbar>
    </>
  )
}

/** The wire while it is being drawn. */
export function Drawing({ fromX, fromY, toX, toY, fromPosition, toPosition, fromHandle, connectionStatus }: ConnectionLineComponentProps<FlowNode>) {
  const [d] = getBezierPath({ sourceX: fromX, sourceY: fromY, sourcePosition: fromPosition, targetX: toX, targetY: toY, targetPosition: toPosition })
  return <path d={d} fill="none" stroke={fromHandle.type === 'source' ? portColor(fromHandle.id ?? 'out') : 'var(--color-fg-3)'} strokeWidth={2} strokeDasharray={connectionStatus === 'valid' ? undefined : '6 5'} />
}

export const nodeTypes = { rule: RuleNodeView }
export const edgeTypes = { wire: Wire }
