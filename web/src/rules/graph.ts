/** The graph of a model rule: its shape on the canvas and the ways to change it. No React here. */
import type { RuleEdge, RuleGraph, RuleNode, RuleNodeKind } from '../api'

/** As the server allows (runtime/rule_graph.rs). */
export const MAX_NODES = 40
export const MAX_BRANCHES = 10
export const MAX_WEIGHT = 100
export const MAX_ROUTE_NAME = 60
export const MAX_ROUTE_DESCRIPTION = 500
export const MAX_INSTRUCTIONS = 2000

/** The canvas snaps to this, and every height below keeps middles on it. */
export const GRID = 10
/** How far a wire runs straight out of its port, under its label. The routes of a router have names of any length, cut to fit. */
export const leadOf = (n: RuleNodeKind) => ({ start: 24, model: 78, split: 58, router: 122 })[n.type]
/** The same for a wire that goes back: past everything that hangs on the outputs. */
const BACK = 126
const COLUMN = 180
const ROW = 40
/** Between two outputs of a node. */
const PORT = 28

export type Port = { id: string; y: number }

export function size(n: RuleNodeKind): { w: number; h: number } {
  if (n.type === 'start') return { w: 150, h: 60 }
  if (n.type === 'model') return { w: 250, h: 80 }
  const taller = PORT * (portIds(n).length - 1) + 40 - 80
  return { w: n.type === 'router' ? 210 : 180, h: 80 + 2 * GRID * Math.max(0, Math.ceil(taller / (2 * GRID))) }
}

function portIds(n: RuleNodeKind): string[] {
  if (n.type === 'start') return ['out']
  if (n.type === 'model') return ['fail', 'limit']
  if (n.type === 'split') return n.weights.map((_, i) => String(i))
  return [...n.routes.map((_, i) => String(i)), 'else']
}

/** The outputs of a node, from the top, and how far down its right side each is. */
export function ports(n: RuleNodeKind): Port[] {
  const ids = portIds(n)
  const middle = size(n).h / 2
  return ids.map((id, i) => ({ id, y: middle + (i - (ids.length - 1) / 2) * PORT }))
}

export const share = (weights: number[], i: number) => weights[i] / Math.max(1, weights.reduce((a, b) => a + b, 0))

export const nodeOf = (g: RuleGraph, id: string) => g.nodes.find((n) => n.id === id)
export const wireOf = (g: RuleGraph, from: string, port: string) => g.edges.find((e) => e.from === from && e.port === port)
export const wireId = (e: { from: string; port: string }) => `${e.from}.${e.port}`

/** Not crypto.randomUUID: panels opened over plain HTTP do not have it. */
export const newId = () => `n${Math.random().toString(36).slice(2, 10)}`

/** The same graph written the same way, whatever order its fields came in. */
export function clean(g: RuleGraph): RuleGraph {
  return {
    nodes: g.nodes.map((n) => {
      const at = { id: n.id, x: Math.round(n.x), y: Math.round(n.y) }
      if (n.type === 'model') return { ...at, type: n.type, credential_id: n.credential_id, model: n.model }
      if (n.type === 'split') return { ...at, type: n.type, weights: n.weights, on_limit: n.on_limit }
      if (n.type === 'router')
        return {
          ...at,
          type: n.type,
          credential_id: n.credential_id,
          model: n.model.trim(),
          instructions: n.instructions.trim(),
          routes: n.routes.map((r) => ({ name: r.name.trim(), description: r.description.trim() })),
          min_probability: n.min_probability,
          on_limit: n.on_limit,
        }
      return { ...at, type: n.type }
    }),
    edges: g.edges.map(({ from, port, to }) => ({ from, port, to })),
  }
}

/** The nodes requests can reach, the start among them. */
export function reachable(g: RuleGraph): Set<string> {
  const seen = new Set<string>()
  const next = g.nodes.filter((n) => n.type === 'start').map((n) => n.id)
  for (let id = next.pop(); id; id = next.pop()) {
    if (seen.has(id)) continue
    seen.add(id)
    for (const e of g.edges) if (e.from === id) next.push(e.to)
  }
  return seen
}

export const canConnect = (g: RuleGraph, from: string, to: string) => from !== to && nodeOf(g, to)?.type !== 'start' && !!nodeOf(g, to)

/** Lead an output to a node, or (without `to`) nowhere. */
export function connect(g: RuleGraph, from: string, port: string, to: string | null): RuleGraph {
  const edges = g.edges.filter((e) => e.from !== from || e.port !== port)
  return { ...g, edges: to && canConnect(g, from, to) ? [...edges, { from, port, to }] : edges }
}

/** The closest free place to where a node should go, going down. */
function free(g: RuleGraph, kind: RuleNodeKind, x: number, y: number) {
  const s = size(kind)
  const snap = (v: number) => Math.round(v / GRID) * GRID
  const at = { x: snap(x), y: snap(y) }
  const hit = () =>
    g.nodes.find((n) => {
      const o = size(n)
      return at.x < n.x + o.w + ROW && n.x < at.x + s.w + ROW && at.y < n.y + o.h + ROW / 2 && n.y < at.y + s.h + ROW / 2
    })
  for (let n = hit(); n; n = hit()) at.y = snap(n.y + size(n).h + ROW)
  return at
}

/** Add a node on its own, or (with `after`) at the end of an output. */
export function add(g: RuleGraph, kind: RuleNodeKind, where: { x: number; y: number } | null, after?: { from: string; port: string }): { g: RuleGraph; id: string } {
  const id = newId()
  const source = after && nodeOf(g, after.from)
  const s = size(kind)
  if (source && !where) {
    const lone = ports(source).filter((p) => p.id === after.port || wireOf(g, source.id, p.id)).length === 1
    const from = lone ? size(source).h / 2 : ports(source).find((p) => p.id === after.port)!.y
    where = { x: source.x + size(source).w + COLUMN, y: source.y + from - s.h / 2 }
  }
  const at = where ?? { x: 0, y: 0 }
  const next = { ...g, nodes: [...g.nodes, { id, ...free(g, kind, at.x, at.y), ...kind }] }
  return { g: after ? connect(next, after.from, after.port, id) : next, id }
}

/** Put a node into a wire. What follows makes room for it. */
export function insert(g: RuleGraph, wire: RuleEdge, kind: RuleNodeKind): { g: RuleGraph; id: string } {
  const source = nodeOf(g, wire.from)!
  const target = nodeOf(g, wire.to)!
  const s = size(kind)
  const x = source.x + size(source).w + COLUMN
  const room = target.x - x - s.w - COLUMN
  if (target.x > source.x && room < 0) g = { ...g, nodes: g.nodes.map((n) => (n.x >= target.x && n.id !== source.id ? { ...n, x: n.x - room } : n)) }
  const made = add(g, kind, { x, y: target.y + size(target).h / 2 - s.h / 2 }, wire)
  let next = made.g
  for (const p of ports(kind)) if (kind.type === 'model' || p.id === '0' || p.id === 'else') next = connect(next, made.id, p.id, wire.to)
  return { g: next, id: made.id }
}

/** Take nodes out. A wire into one goes on to where that one led when it failed. */
export function remove(g: RuleGraph, ids: Iterable<string>): RuleGraph {
  for (const id of ids) {
    const n = nodeOf(g, id)
    if (!n || n.type === 'start') continue
    const out = (port: string) => {
      const to = wireOf(g, id, port)?.to
      return to === id ? undefined : to
    }
    const on = n.type !== 'model' ? ports(n).map((p) => out(p.id)).find(Boolean) : out('fail')
    const edges = g.edges.flatMap((e) => {
      if (e.from === id) return []
      if (e.to !== id) return [e]
      const to = (e.port === 'limit' && out('limit')) || on
      return to && to !== e.from ? [{ ...e, to }] : []
    })
    g = { nodes: g.nodes.filter((x) => x.id !== id), edges }
  }
  return g
}

/** Change what a node does. Branches and routes keep their wires: `kept` lists the old index of each new one. */
export function change(g: RuleGraph, id: string, kind: RuleNodeKind, kept?: (number | null)[]): RuleGraph {
  const nodes = g.nodes.map((n) => {
    if (n.id !== id) return n
    // A node that grows does so around its middle.
    const y = n.y + (size(n).h - size(kind).h) / 2
    return { id, x: n.x, y, ...kind } as RuleNode
  })
  if (!kept) return { ...g, nodes }
  const edges = g.edges.flatMap((e) => {
    if (e.from !== id || e.port === 'else') return [e]
    const i = kept.indexOf(Number(e.port))
    return i < 0 ? [] : [{ ...e, port: String(i) }]
  })
  return { nodes, edges }
}

/** Every node in its place: columns from the start on, each node beside the outputs that lead to it. */
export function tidy(g: RuleGraph): RuleGraph {
  const place = new Map<string, { x: number; y: number }>()
  const left = new Set(g.nodes.map((n) => n.id))
  let top = 0
  const roots = [...g.nodes].sort((a, b) => rank(a) - rank(b))
  function rank(n: RuleNode) {
    return n.type === 'start' ? 0 : g.edges.some((e) => e.to === n.id) ? 2 : 1
  }
  for (const root of roots) {
    if (!left.has(root.id)) continue
    const depth = new Map<string, number>()
    const visit = (id: string, d: number, path: Set<string>) => {
      if (!left.has(id) || path.has(id) || (depth.get(id) ?? -1) >= d) return
      depth.set(id, d)
      path.add(id)
      for (const p of ports(nodeOf(g, id)!)) {
        const to = wireOf(g, id, p.id)?.to
        if (to) visit(to, d + 1, path)
      }
      path.delete(id)
    }
    visit(root.id, root.type === 'start' ? 0 : 1, new Set())

    const columns: RuleNode[][] = []
    for (const [id, d] of depth) (columns[d] ??= []).push(nodeOf(g, id)!)
    const middle = new Map<string, number>()
    let x = size({ type: 'start' }).w + COLUMN
    if (depth.get(root.id) === 0) x = 0
    for (const column of columns) {
      if (!column) continue
      /** Beside what leads there: its middle when it leads nowhere else, its output otherwise. */
      const wanted = (n: RuleNode) => {
        const from = g.edges.filter((e) => e.to === n.id && middle.has(e.from) && depth.get(e.from)! < depth.get(n.id)!)
        if (from.length === 0) return 0
        const ys = from.map((e) => {
          const s = nodeOf(g, e.from)!
          const lone = new Set(g.edges.filter((o) => o.from === s.id).map((o) => o.to)).size === 1
          return middle.get(s.id)! + (lone ? 0 : ports(s).find((p) => p.id === e.port)!.y - size(s).h / 2)
        })
        return ys.reduce((a, b) => a + b, 0) / ys.length
      }
      const list = column.map((n) => ({ n, want: wanted(n), h: size(n).h, y: 0 })).sort((a, b) => a.want - b.want)
      list.forEach((e, i) => {
        const above = list[i - 1]
        e.y = above ? Math.max(e.want, above.y + above.h / 2 + ROW + e.h / 2) : e.want
      })
      const off = list.reduce((sum, e) => sum + e.y - e.want, 0) / list.length
      for (const e of list) middle.set(e.n.id, Math.round((e.y - off) / GRID) * GRID)
      for (const e of list) place.set(e.n.id, { x, y: middle.get(e.n.id)! - e.h / 2 })
      x += Math.max(...column.map((n) => size(n).w)) + COLUMN
    }
    // What no wire leads to goes below the rest.
    const highest = Math.min(...[...depth.keys()].map((id) => place.get(id)!.y))
    const down = root.type === 'start' ? 0 : top - highest
    for (const id of depth.keys()) {
      const at = place.get(id)!
      at.y += down
      left.delete(id)
      top = Math.max(top, at.y + size(nodeOf(g, id)!).h + 2 * ROW)
    }
  }
  return { ...g, nodes: g.nodes.map((n) => ({ ...n, ...place.get(n.id)! })) }
}

/** Rules written without positions (through the API, or before there was a canvas) get a layout. */
export const laidOut = (g: RuleGraph) => (g.nodes.length > 1 && g.nodes.every((n) => n.x === g.nodes[0].x && n.y === g.nodes[0].y) ? tidy(g) : g)

/** The line of a wire and its middle. One that goes back runs along `lane`, below the nodes. */
export function route(x1: number, y1: number, x2: number, y2: number, lane: number, lead: number) {
  let x = x1 + lead
  if (x2 >= x + 24) {
    const bend = Math.max(30, (x2 - x) * 0.55)
    return { d: `M${x1} ${y1}H${x}C${x + bend} ${y1} ${x2 - bend} ${y2} ${x2} ${y2}`, x: (x + x2) / 2, y: (y1 + y2) / 2 }
  }
  x = x1 + BACK
  const r = 14
  const back = x2 - 34
  const down = (y: number) => (lane > y ? 1 : -1)
  const d = [
    `M${x1} ${y1}H${x - r}`,
    `Q${x} ${y1} ${x} ${y1 + r * down(y1)}`,
    `V${lane - r * down(y1)}`,
    `Q${x} ${lane} ${x - r} ${lane}`,
    `H${back + r}`,
    `Q${back} ${lane} ${back} ${lane - r * down(y2)}`,
    `V${y2 + r * down(y2)}`,
    `Q${back} ${y2} ${back + r} ${y2}`,
    `H${x2}`,
  ]
  return { d: d.join(''), x: (x + back) / 2, y: lane }
}

/** How far down a wire that goes back runs: below its ends and whatever is between them. */
export function laneOf(g: RuleGraph, e: RuleEdge) {
  const from = nodeOf(g, e.from)!
  const to = nodeOf(g, e.to)!
  const gap = e.port === 'limit' ? 44 : 30
  const bottom = (n: RuleNode) => n.y + size(n).h
  let lane = Math.max(bottom(from), bottom(to)) + gap
  const [left, right] = [to.x - 40, from.x + size(from).w + BACK]
  const hit = () => g.nodes.find((n) => n.x < right && n.x + size(n).w > left && n.y - 10 < lane && lane < bottom(n) + 10)
  for (let n = hit(); n; n = hit()) lane = bottom(n) + gap
  return lane
}

/** Whether a wire goes back rather than on. */
export const goesBack = (g: RuleGraph, e: RuleEdge) => {
  const from = nodeOf(g, e.from)!
  return nodeOf(g, e.to)!.x < from.x + size(from).w + leadOf(from) + 24
}

export type Problem = 'model' | 'provider' | 'routes' | 'start'

/** Every route has a name, and no two the same: the model answers with it. */
const named = (routes: { name: string }[]) => new Set(routes.map((r) => r.name.trim()).filter(Boolean)).size === routes.length

/** What keeps a rule from being saved: by node, the start among them. */
export function problems(g: RuleGraph, providers: { id: string; chats: boolean; decides: boolean }[]): Map<string, Problem> {
  const found = new Map<string, Problem>()
  const reached = reachable(g)
  for (const n of g.nodes) {
    if (n.type === 'model' || n.type === 'router') {
      const p = providers.find((p) => p.id === n.credential_id)
      if (!p || !(n.type === 'model' ? p.chats !== false : p.decides)) found.set(n.id, 'provider')
      else if (!n.model.trim()) found.set(n.id, 'model')
      else if (n.type === 'router' && !named(n.routes)) found.set(n.id, 'routes')
    } else if (n.type === 'start' && !g.nodes.some((m) => m.type === 'model' && reached.has(m.id))) found.set(n.id, 'start')
  }
  return found
}
