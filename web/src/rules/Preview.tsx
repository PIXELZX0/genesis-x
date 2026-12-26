import type { Provider, RuleGraph } from '../api'
import { portColor, tintOf } from './colors'
import { goesBack, laidOut, laneOf, leadOf, nodeOf, ports, route, share, size } from './graph'

/** A rule's canvas in small, for lists. */
export function RulePreview({ graph, providers }: { graph: RuleGraph; providers: Provider[] }) {
  const g = laidOut(graph)
  const boxes = g.nodes.map((n) => ({ n, ...size(n) }))
  const back = g.edges.filter((e) => goesBack(g, e))
  const left = Math.min(...boxes.map((b) => b.n.x)) - 50
  const top = Math.min(...boxes.map((b) => b.n.y)) - 20
  const right = Math.max(...boxes.map((b) => b.n.x + b.w)) + (back.length ? 140 : 20)
  const bottom = Math.max(...boxes.map((b) => b.n.y + b.h), ...back.map((e) => laneOf(g, e))) + 20
  return (
    <svg aria-hidden viewBox={`${left} ${top} ${right - left} ${bottom - top}`} preserveAspectRatio="xMinYMid meet" className="block h-9 w-full max-w-[220px]">
      {g.edges.map((e) => {
        const from = nodeOf(g, e.from)!
        const to = nodeOf(g, e.to)!
        const y = ports(from).find((p) => p.id === e.port)?.y ?? 0
        const { d } = route(from.x + size(from).w, from.y + y, to.x, to.y + size(to).h / 2, laneOf(g, e), leadOf(from))
        return <path key={`${e.from}.${e.port}`} d={d} fill="none" stroke={portColor(e.port)} strokeWidth={from.type === 'split' ? 1 + 1.5 * share(from.weights, Number(e.port)) : 1.25} vectorEffect="non-scaling-stroke" />
      })}
      {boxes.map(({ n, w, h }) => {
        const tint = n.type === 'model' ? tintOf(providers, n.credential_id) : n.type === 'start' ? 'var(--color-ink)' : 'var(--color-run)'
        return <rect key={n.id} x={n.x} y={n.y} width={w} height={h} rx={n.type === 'start' ? h / 2 : 18} fill={n.type === 'start' ? tint : `color-mix(in srgb, ${tint} 30%, var(--color-bg))`} stroke={tint} strokeWidth={1} vectorEffect="non-scaling-stroke" />
      })}
    </svg>
  )
}
