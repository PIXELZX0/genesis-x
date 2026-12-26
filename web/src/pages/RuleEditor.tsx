/** The canvas a model rule is drawn on: nodes for its models, wires for where a request goes next. */
import '@xyflow/react/dist/base.css'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Background, Position, ReactFlow, ReactFlowProvider, useReactFlow, useViewport, type OnConnectEnd, type OnEdgesChange, type OnNodesChange } from '@xyflow/react'
import { ArrowLeft, Maximize, Minus, Network, Plus, Redo2, RotateCcw, Undo2, Workflow } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom'
import { api, chatProviders, firstModel, post, put, ruleProviders, type ModelRule, type Provider, type ProviderUsage, type RuleEdge, type RuleGraph, type RuleNodeKind } from '../api'
import { announce, PHONE, useMedia, usePageTitle } from '../components/a11y'
import { useModelRules } from '../components/ModelPicker'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Button, cx, Empty, ErrorText } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { CanvasContext, Drawing, edgeTypes, nodeLabel, nodeTypes, portLabel, type Canvas, type FlowEdge, type FlowNode } from '../rules/canvas'
import * as G from '../rules/graph'
import { Inspector, Palette } from '../rules/panels'

export default function RuleEditor() {
  const { id = 'new' } = useParams()
  const { org, isAdmin } = useOrg()
  const { state } = useLocation() as { state: { editor?: string } | null }
  const rules = useModelRules()
  const providers = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`), select: ruleProviders })
  const rule = rules.data?.find((r) => r.id === id)
  if (!rules.data || !providers.data) return <Page>{(rules.error ?? providers.error) ? <ErrorText error={rules.error ?? providers.error} /> : null}</Page>
  if (id === 'new' ? !isAdmin || chatProviders(providers.data).length === 0 : !rule)
    return (
      <Page>
        <Empty icon={<Workflow size={26} />} title={t('rules.missing')}>
          <Link to="/providers" className="underline underline-offset-4 hover:text-fg">
            {t('rules.back')}
          </Link>
        </Empty>
      </Page>
    )
  return (
    // Saving a new rule gives it an address of its own; the canvas stays as it is.
    <ReactFlowProvider key={`${org.id}/${state?.editor ?? id}`}>
      <Editor id={id} rule={rule} providers={providers.data} readOnly={!isAdmin} />
    </ReactFlowProvider>
  )
}

/** A new rule: the first model there is, to start from. */
function blank(all: Provider[]): RuleGraph {
  const providers = chatProviders(all)
  const start: RuleGraph = { nodes: [{ id: 'start', type: 'start', x: 0, y: 0 }], edges: [] }
  const p = providers.find((x) => firstModel(x)) ?? providers[0]
  return G.add(start, { type: 'model', credential_id: p.id, model: firstModel(p) }, null, { from: 'start', port: 'out' }).g
}

type Doc = { name: string; graph: RuleGraph }
const text = (d: Doc) => JSON.stringify({ name: d.name.trim(), graph: G.clean(d.graph) })

/** Changes not saved yet wait in the tab, so leaving the page or reloading it loses nothing. */
const drafts = {
  read(key: string, base: string): Doc | null {
    try {
      const d = JSON.parse(sessionStorage.getItem(key) ?? 'null') as (Doc & { base: string }) | null
      return d && d.base === base ? { name: d.name, graph: d.graph } : null
    } catch {
      return null
    }
  },
  write(key: string, base: string, d: Doc | null) {
    try {
      if (d) sessionStorage.setItem(key, JSON.stringify({ ...d, base }))
      else sessionStorage.removeItem(key)
    } catch {
      // Without storage they last as long as the page.
    }
  },
}

/** The graph with its past. Edits in a row with the same `key` undo together. */
function useGraph(first: RuleGraph) {
  const [s, set] = useState({ past: [] as RuleGraph[], now: first, ahead: [] as RuleGraph[], key: null as string | null })
  const edit = useCallback(
    (change: RuleGraph | ((g: RuleGraph) => RuleGraph), key: string | null = null) =>
      set((s) => {
        const now = typeof change === 'function' ? change(s.now) : change
        if (now === s.now) return s
        return { past: key && key === s.key ? s.past : [...s.past.slice(-99), s.now], now, ahead: [], key }
      }),
    [],
  )
  const undo = useCallback(() => set((s) => (s.past.length ? { past: s.past.slice(0, -1), now: s.past.at(-1)!, ahead: [s.now, ...s.ahead], key: null } : s)), [])
  const redo = useCallback(() => set((s) => (s.ahead.length ? { past: [...s.past, s.now], now: s.ahead[0], ahead: s.ahead.slice(1), key: null } : s)), [])
  const reset = useCallback((now: RuleGraph) => set({ past: [], now, ahead: [], key: null }), [])
  return { g: s.now, edit, undo, redo, reset, canUndo: s.past.length > 0, canRedo: s.ahead.length > 0 }
}

type Adding = { after?: { from: string; port: string }; into?: RuleEdge; at?: { x: number; y: number } }
type Picked = { nodes: string[]; wires: string[] }
const NONE: Picked = { nodes: [], wires: [] }

/** The least zoom at which a node's words can be read on a phone. */
const READABLE = 0.72

const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches

function Editor({ id, rule, providers, readOnly }: { id: string; rule?: ModelRule; providers: Provider[]; readOnly: boolean }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const flow = useReactFlow<FlowNode, FlowEdge>()
  const phone = useMedia(PHONE)
  const pane = useRef<HTMLDivElement>(null)
  const nameField = useRef<HTMLInputElement>(null)

  // What is saved, and what is on the canvas.
  const [fresh] = useState<Doc>(() => ({ name: '', graph: blank(providers) }))
  const saved = useMemo<Doc>(() => (rule ? { name: rule.name, graph: G.laidOut(rule.graph) } : fresh), [rule, fresh])
  const base = rule ? text(saved) : 'new'
  const key = `gx.rule.${org.id}.${id}`
  const [first] = useState(() => (readOnly ? null : drafts.read(key, base)) ?? saved)
  const { g, edit, undo, redo, reset, canUndo, canRedo } = useGraph(first.graph)
  const [name, setName] = useState(first.name)
  const dirty = !readOnly && text({ name, graph: g }) !== text(saved)
  usePageTitle(name.trim() || t('rules.add'))
  useEffect(() => {
    if (!readOnly) drafts.write(key, base, dirty ? { name, graph: g } : null)
  }, [readOnly, key, base, dirty, name, g])
  // Someone else saved it: show that, unless there are changes here.
  const shown = useRef(base)
  useEffect(() => {
    if (shown.current === base) return
    const before = shown.current
    shown.current = base
    if (before === text({ name, graph: g })) {
      setName(saved.name)
      reset(saved.graph)
    }
  }, [base, saved, name, g, reset])

  const [picked, setPicked] = useState<Picked>(NONE)
  const [adding, setAdding] = useState<Adding | null>(null)
  const [hot, setHotNow] = useState<string | null>(null)
  const [tried, setTried] = useState(false)
  const one = picked.nodes.length === 1 && picked.wires.length === 0 ? G.nodeOf(g, picked.nodes[0]) : undefined
  const panel = !!adding || !!one

  const usage = useQuery({ queryKey: ['provider-usage', org.id], queryFn: () => api<ProviderUsage[]>(`/api/orgs/${org.id}/providers/usage`), refetchInterval: 10_000 })
  const loads = useMemo(() => new Map((usage.data ?? []).flatMap((u) => (u.load ? [[u.id, u.load] as const] : []))), [usage.data])
  const problems = useMemo(() => G.problems(g, providers), [g, providers])
  const reached = useMemo(() => G.reachable(g), [g])

  /** The part of the canvas no panel covers. */
  const room = (open: boolean) => {
    const box = pane.current!.getBoundingClientRect()
    return { width: box.width - (open && !phone ? 360 : 0), height: open && phone ? box.height * 0.44 : box.height }
  }
  const fit = (open = panel, slow = !still()) => {
    const r = room(open)
    const box = pane.current!.getBoundingClientRect()
    const edge = phone ? 24 : 56
    const bottom = open && phone ? box.height - r.height + 16 : 72
    return flow.fitView({ padding: { top: phone ? 72 : edge, left: edge, right: box.width - r.width + (phone ? 60 : 140), bottom }, maxZoom: 1, minZoom: 0.2, duration: slow ? 350 : 0 })
  }
  /** The first look: everything, or where it starts when that would be too small to read. */
  const begin = async () => {
    await fit(false, false)
    const start = g.nodes.find((n) => n.type === 'start')
    if (!phone || !start || flow.getZoom() >= READABLE) return
    const box = pane.current!.getBoundingClientRect()
    flow.setViewport({ zoom: READABLE, x: 20 - start.x * READABLE, y: box.height * 0.42 - (start.y + G.size(start).h / 2) * READABLE })
  }
  /** Bring a node into view, if it is not. On a phone it also gets large enough to read. */
  const reveal = (graph: RuleGraph, id: string, open = true) => {
    const n = G.nodeOf(graph, id)
    if (!n || !pane.current) return
    const s = G.size(n)
    const r = room(open)
    if (phone && flow.getZoom() < READABLE) {
      flow.setViewport({ zoom: READABLE, x: r.width / 2 - (n.x + s.w / 2) * READABLE, y: r.height / 2 - (n.y + s.h / 2) * READABLE }, { duration: still() ? 0 : 350 })
      return
    }
    const { x, y, zoom } = flow.getViewport()
    const at = { left: n.x * zoom + x, top: n.y * zoom + y, right: (n.x + s.w) * zoom + x, bottom: (n.y + s.h) * zoom + y }
    // As far as it takes: its outputs on the right show too, and its start wins where not all fits.
    const spare = phone ? 20 : 40
    const by = (from: number, to: number, max: number) => {
      const back = Math.min(0, max - to)
      return from + back < spare ? spare - from : back
    }
    const dx = by(at.left, at.right + (phone ? 40 : 130 * zoom), r.width)
    const dy = by(at.top, at.bottom + spare, r.height)
    if (dx || dy) flow.setViewport({ zoom, x: x + dx, y: y + dy }, { duration: still() ? 0 : 350 })
  }
  const show = (graph: RuleGraph, id: string) => {
    setPicked({ nodes: [id], wires: [] })
    setAdding(null)
    reveal(graph, id)
  }

  const place = (kind: RuleNodeKind) => {
    const a = adding ?? {}
    const wire = a.into ?? (a.after && G.wireOf(g, a.after.from, a.after.port))
    let made
    if (wire) {
      made = G.insert(g, wire, kind)
      if (a.at) made.g = { ...made.g, nodes: made.g.nodes.map((n) => (n.id === made!.id ? { ...n, ...snapped(a.at!, kind) } : n)) }
    } else {
      const middle = () => {
        const { x, y, zoom } = flow.getViewport()
        const r = room(true)
        return snapped({ x: (r.width / 2 - x) / zoom - G.size(kind).w / 2, y: (r.height / 2 - y) / zoom }, kind)
      }
      made = G.add(g, kind, a.at ? snapped(a.at, kind) : a.after ? null : middle(), a.after)
    }
    edit(made.g)
    show(made.g, made.id)
    announce(t('rules.added', { name: nodeLabel(kind, providers) }))
  }
  const link = (from: string, port: string, to: string | null) => edit((g) => G.connect(g, from, port, to))
  const erase = () => {
    if (picked.nodes.length + picked.wires.length === 0) return
    edit((g) => G.remove({ ...g, edges: g.edges.filter((e) => !picked.wires.includes(G.wireId(e))) }, picked.nodes))
    setPicked(NONE)
  }
  const duplicate = () => {
    if (!one || one.type === 'start' || g.nodes.length >= G.MAX_NODES) return
    const { id: _, x, y, ...kind } = one
    const made = G.add(g, kind as RuleNodeKind, { x: x + 40, y: y + G.size(one).h + 40 })
    edit(made.g)
    show(made.g, made.id)
  }

  const save = useMutation({
    mutationFn: (): Promise<{ id?: string }> => {
      const body = { name: name.trim(), graph: G.clean(g) }
      return rule ? put(`/api/model-rules/${rule.id}`, body) : post(`/api/orgs/${org.id}/model-rules`, body)
    },
    onSuccess: async (r) => {
      setTried(false)
      qc.invalidateQueries({ queryKey: ['agents'] })
      qc.invalidateQueries({ queryKey: ['agent'] })
      await qc.invalidateQueries({ queryKey: ['model-rules', org.id] })
      if (r.id) {
        drafts.write(key, base, null)
        nav(`/providers/rules/${r.id}`, { replace: true, state: { editor: 'new' } })
      }
      announce(t('rules.saved'))
    },
  })
  const submit = () => {
    if (readOnly || save.isPending || (rule && !dirty)) return
    setTried(true)
    const wrong = [...problems][0]
    if (wrong) {
      show(g, wrong[0])
      return announce(t(`rules.problem.${wrong[1]}`))
    }
    if (!name.trim()) return nameField.current?.focus()
    save.mutate()
  }
  const discard = async () => {
    if (!(await askConfirm(t('rules.discardConfirm'), t('rules.discard')))) return
    setName(saved.name)
    reset(saved.graph)
    setPicked(NONE)
    setAdding(null)
    setTried(false)
    save.reset()
  }

  // The keys of every canvas editor. In a field they belong to the field.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {})
  keys.current = (e) => {
    if (e.defaultPrevented || e.isComposing || document.querySelector('[aria-modal=true]')) return
    const typing = e.target instanceof Element && !!e.target.closest('input:not([type=range]), textarea, [role=combobox]')
    const mod = e.metaKey || e.ctrlKey
    const k = e.key.toLowerCase()
    const run = (f: () => void) => {
      e.preventDefault()
      f()
    }
    if (e.key === 'Escape' && (adding || picked !== NONE)) {
      setAdding(null)
      if (!adding) setPicked(NONE)
    } else if (readOnly) return
    else if (mod && k === 's') run(submit)
    else if (typing) return
    else if (mod && ((k === 'z' && e.shiftKey) || k === 'y')) run(redo)
    else if (mod && k === 'z') run(undo)
    else if (mod && k === 'd') run(duplicate)
    else if (e.key === 'Delete' || e.key === 'Backspace') run(erase)
  }
  useEffect(() => {
    const down = (e: KeyboardEvent) => keys.current(e)
    window.addEventListener('keydown', down)
    return () => window.removeEventListener('keydown', down)
  }, [])

  // Lit until the mouse has had time to get from the wire to its buttons.
  const cooling = useRef<ReturnType<typeof setTimeout>>(undefined)
  const setHot = useCallback((id: string | null) => {
    clearTimeout(cooling.current)
    if (id) setHotNow(id)
    else cooling.current = setTimeout(() => setHotNow(null), 250)
  }, [])

  const canvas: Canvas = {
    g,
    providers,
    loads,
    // A new rule is not wrong before it is saved, except where something is gone.
    problems: tried || rule ? problems : new Map(),
    reached,
    readOnly,
    hot,
    setHot,
    extend: (from, port) => {
      setPicked(NONE)
      setAdding({ after: { from, port } })
      reveal(g, from)
    },
    open: (into) => {
      setPicked(NONE)
      setAdding({ into })
      reveal(g, into.from)
    },
    cut: (w) => {
      link(w.from, w.port, null)
      setPicked(NONE)
      setHotNow(null)
    },
  }

  const nodes = useMemo<FlowNode[]>(
    () =>
      g.nodes.map((n) => {
        const s = G.size(n)
        return {
          id: n.id,
          type: 'rule',
          position: { x: n.x, y: n.y },
          data: { n },
          width: s.w,
          height: s.h,
          measured: { width: s.w, height: s.h },
          selected: picked.nodes.includes(n.id),
          ariaLabel: nodeLabel(n, providers),
          zIndex: 1,
          // Known beforehand, so wires never wait for the page to be measured.
          handles: [
            ...(n.type === 'start' ? [] : [{ type: 'target' as const, position: Position.Left, x: -4, y: s.h / 2 - 10, width: 8, height: 20 }]),
            ...G.ports(n).map((p) => ({ id: p.id, type: 'source' as const, position: Position.Right, x: s.w - 6, y: p.y - 6, width: 12, height: 12 })),
          ],
        }
      }),
    [g.nodes, picked.nodes, providers],
  )
  const edges = useMemo<FlowEdge[]>(
    () =>
      g.edges.map((wire) => {
        const from = G.nodeOf(g, wire.from)!
        const to = G.nodeOf(g, wire.to)!
        const label = portLabel(from, wire.port)
        return {
          id: G.wireId(wire),
          type: 'wire',
          source: wire.from,
          sourceHandle: wire.port,
          target: wire.to,
          selected: picked.wires.includes(G.wireId(wire)),
          ariaLabel: `${nodeLabel(from, providers)}${label && ` (${label})`} → ${nodeLabel(to, providers)}`,
          data: { wire, lane: G.laneOf(g, wire), width: from.type === 'split' ? 1.5 + 4.5 * G.share(from.weights, Number(wire.port)) : 2, dim: !reached.has(wire.from) },
        }
      }),
    [g, picked.wires, providers, reached],
  )

  const drag = useRef(0)
  const onNodesChange: OnNodesChange<FlowNode> = (changes) => {
    const moved = new Map<string, { x: number; y: number }>()
    for (const c of changes) if (c.type === 'position' && c.position) moved.set(c.id, c.position)
    if (!readOnly && moved.size)
      edit((g) => {
        const off = g.nodes.some((n) => moved.has(n.id) && (moved.get(n.id)!.x !== n.x || moved.get(n.id)!.y !== n.y))
        return off ? { ...g, nodes: g.nodes.map((n) => ({ ...n, ...moved.get(n.id) })) } : g
      }, `move:${drag.current}`)
    pick('nodes', changes)
  }
  const onEdgesChange: OnEdgesChange<FlowEdge> = (changes) => pick('wires', changes)
  const pick = (what: keyof Picked, changes: Iterable<{ type: string }>) => {
    const list = [...changes].filter((c): c is { type: 'select'; id: string; selected: boolean } => c.type === 'select')
    if (list.length === 0) return
    if (list.some((c) => c.selected)) setAdding(null)
    setPicked((p) => {
      const ids = new Set(p[what])
      for (const c of list) c.selected ? ids.add(c.id) : ids.delete(c.id)
      const next = { ...p, [what]: [...ids] }
      return next.nodes.length + next.wires.length ? next : NONE
    })
  }
  /** A wire let go over a node goes into it; over empty canvas, it asks what to put there. */
  const onConnectEnd: OnConnectEnd = (e, s) => {
    if (!s.fromHandle || s.fromHandle.type !== 'source' || s.toHandle) return
    const at = 'changedTouches' in e ? e.changedTouches[0] : e
    const over = document.elementFromPoint(at.clientX, at.clientY)
    const after = { from: s.fromNode.id, port: s.fromHandle.id ?? 'out' }
    const node = over?.closest<HTMLElement>('.react-flow__node')?.dataset.id
    if (node) return link(after.from, after.port, node)
    if (over?.closest('.react-flow__pane')) {
      setPicked(NONE)
      setAdding({ after, at: flow.screenToFlowPosition({ x: at.clientX, y: at.clientY }) })
    }
  }

  // Picked with the keyboard, or by a tap: where the panel leaves room.
  const oneId = one?.id
  const latest = useRef(g)
  latest.current = g
  useEffect(() => {
    if (oneId) reveal(latest.current, oneId)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [oneId])

  return (
    <div className="flex h-full flex-col">
      <header className="flex h-[64px] shrink-0 items-center gap-2 border-b border-line px-3 md:gap-3 md:px-4">
        <Link to="/providers" aria-label={t('rules.back')} title={t('rules.back')} className="flex size-9 shrink-0 items-center justify-center rounded-ui text-fg-2 hover:bg-surface hover:text-fg pointer-coarse:size-11">
          <ArrowLeft size={18} aria-hidden />
        </Link>
        <div className="min-w-0 flex-1">
          <div className="mb-1 truncate px-2 text-[11.5px] leading-none text-fg-3 max-md:hidden">{t('rules.title')}</div>
          <input
            ref={nameField}
            value={name}
            maxLength={64}
            readOnly={readOnly}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && e.currentTarget.blur()}
            placeholder={t('rules.namePh')}
            aria-label={t('common.name')}
            aria-invalid={tried && !name.trim()}
            className={cx('field-sizing-content max-w-full min-w-40 truncate rounded-ui border bg-transparent px-2 py-0.5 text-[16px] font-semibold tracking-tight placeholder:font-normal placeholder:text-fg-3', tried && !name.trim() ? 'border-err' : 'border-transparent', !readOnly && 'hover:border-line-strong')}
          />
        </div>
        {!!rule?.agent_count && <span className="text-[12.5px] whitespace-nowrap text-fg-3 max-lg:hidden">{t('rules.agents', { n: rule.agent_count })}</span>}
        {!readOnly && (
          <>
            <span className="flex items-center gap-2 text-[12.5px] whitespace-nowrap text-fg-2 max-md:sr-only">
              {(dirty || rule) && <span aria-hidden className={cx('size-[7px] rounded-full', dirty ? 'bg-warn' : 'bg-ok')} />}
              {dirty ? t('rules.unsaved') : rule ? t('rules.saved') : ''}
            </span>
            {dirty && (
              <Button variant="ghost" icon={<RotateCcw size={16} className="md:hidden" />} aria-label={t('rules.discard')} className="max-md:px-3" onClick={discard}>
                <span className="max-md:hidden">{t('rules.discard')}</span>
              </Button>
            )}
            <Button variant="primary" disabled={save.isPending || (!!rule && !dirty)} onClick={submit}>
              {t('common.save')}
            </Button>
          </>
        )}
      </header>
      <div ref={pane} className="rule-canvas relative min-h-0 flex-1">
        <CanvasContext.Provider value={canvas}>
          <ReactFlow<FlowNode, FlowEdge>
            nodes={nodes}
            edges={edges}
            nodeTypes={nodeTypes}
            edgeTypes={edgeTypes}
            onNodesChange={onNodesChange}
            onEdgesChange={onEdgesChange}
            onNodeDragStart={() => drag.current++}
            onPaneClick={() => setAdding(null)}
            onConnect={(c) => link(c.source, c.sourceHandle ?? 'out', c.target)}
            onConnectEnd={onConnectEnd}
            onReconnect={(old, c) => edit((g) => G.connect(G.connect(g, old.source, old.sourceHandle!, null), c.source, c.sourceHandle ?? 'out', c.target))}
            isValidConnection={(c) => G.canConnect(g, c.source, c.target)}
            onEdgeMouseEnter={(_, e) => setHot(e.id)}
            onEdgeMouseLeave={() => setHot(null)}
            onInit={begin}
            connectionLineComponent={Drawing}
            connectionRadius={28}
            nodesDraggable={!readOnly}
            nodesConnectable={!readOnly}
            edgesReconnectable={!readOnly}
            deleteKeyCode={null}
            zIndexMode="manual"
            snapToGrid
            snapGrid={[G.GRID, G.GRID]}
            minZoom={0.2}
            maxZoom={2}
            panOnScroll
            zoomOnDoubleClick={false}
            forceColorMode="dark"
            aria-label={t('rules.canvas')}
            ariaLabelConfig={{
              'node.a11yDescription.default': t(readOnly ? 'rules.a11y.look' : 'rules.a11y.node'),
              'node.a11yDescription.keyboardDisabled': t('rules.a11y.look'),
              'node.a11yDescription.ariaLiveMessage': ({ x, y }) => t('rules.a11y.moved', { x: Math.round(x), y: Math.round(y) }),
              'edge.a11yDescription.default': t(readOnly ? 'rules.a11y.look' : 'rules.a11y.wire'),
            }}
          >
            <Background gap={20} size={1.5} color="var(--color-line-strong)" />
          </ReactFlow>
        </CanvasContext.Provider>

        {!!save.error && (
          <div className="absolute top-3 left-1/2 z-10 w-max max-w-[calc(100%-1.5rem)] -translate-x-1/2 rounded-ui bg-bg">
            <ErrorText error={save.error} />
          </div>
        )}
        {!readOnly && !panel && (
          <Button icon={<Plus size={16} />} aria-label={t('rules.addNode')} onClick={() => setAdding({})} className="absolute top-3 right-3 z-10 bg-surface shadow-lg hover:bg-raised">
            <span className="max-md:hidden">{t('rules.addNode')}</span>
          </Button>
        )}
        <Controls
          readOnly={readOnly}
          canUndo={canUndo}
          canRedo={canRedo}
          onUndo={undo}
          onRedo={redo}
          onFit={() => fit()}
          onTidy={() => {
            edit(G.tidy)
            requestAnimationFrame(() => fit())
          }}
        />
        {adding ? (
          <Palette
            key={JSON.stringify(adding)}
            g={g}
            providers={providers}
            title={t(adding.after ? 'rules.next' : adding.into ? 'rules.insert' : 'rules.addNode')}
            from={adding.after?.from}
            onAdd={place}
            onLink={(to) => {
              link(adding.after!.from, adding.after!.port, to)
              setAdding(null)
            }}
            onClose={() => setAdding(null)}
          />
        ) : (
          one && (
            <Inspector
              key={one.id}
              g={g}
              n={one}
              providers={providers}
              load={'credential_id' in one ? loads.get(one.credential_id) : undefined}
              readOnly={readOnly}
              onChange={(kind, key, kept) => edit((g) => G.change(g, one.id, kind, kept), key)}
              onLink={(port, to) => link(one.id, port, to)}
              onExtend={(port) => canvas.extend(one.id, port)}
              onDuplicate={duplicate}
              onRemove={erase}
              onClose={() => setPicked(NONE)}
            />
          )
        )}
      </div>
    </div>
  )
}

/** A dropped wire's end is where the new node's input goes. */
function snapped(at: { x: number; y: number }, kind: RuleNodeKind) {
  const snap = (v: number) => Math.round(v / G.GRID) * G.GRID
  return { x: snap(at.x), y: snap(at.y - G.size(kind).h / 2) }
}

function Controls({ readOnly, canUndo, canRedo, onUndo, onRedo, onFit, onTidy }: { readOnly: boolean; canUndo: boolean; canRedo: boolean; onUndo: () => void; onRedo: () => void; onFit: () => void; onTidy: () => void }) {
  const flow = useReactFlow()
  const { zoom } = useViewport()
  const slow = { duration: still() ? 0 : 200 }
  return (
    <div role="toolbar" aria-label={t('rules.tools')} className="absolute bottom-3 left-3 z-10 flex items-center rounded-[10px] border border-line-strong bg-surface p-1 shadow-lg">
      {!readOnly && (
        <>
          <Tool label={t('rules.undo')} disabled={!canUndo} onClick={onUndo}>
            <Undo2 size={16} />
          </Tool>
          <Tool label={t('rules.redo')} disabled={!canRedo} onClick={onRedo}>
            <Redo2 size={16} />
          </Tool>
          <span aria-hidden className="mx-1 h-5 w-px bg-line-strong" />
        </>
      )}
      <Tool label={t('rules.zoomOut')} onClick={() => flow.zoomOut(slow)} className="max-md:hidden">
        <Minus size={16} />
      </Tool>
      <button type="button" title={t('rules.zoomReset')} aria-label={t('rules.zoomReset')} onClick={() => flow.zoomTo(1, slow)} className="h-8 w-12 cursor-pointer rounded-ui text-center font-mono text-[12px] text-fg-2 hover:bg-line hover:text-fg max-md:hidden">
        {Math.round(zoom * 100)}%
      </button>
      <Tool label={t('rules.zoomIn')} onClick={() => flow.zoomIn(slow)} className="max-md:hidden">
        <Plus size={16} />
      </Tool>
      <Tool label={t('rules.fit')} onClick={onFit}>
        <Maximize size={15} />
      </Tool>
      {!readOnly && (
        <Tool label={t('rules.tidy')} onClick={onTidy}>
          <Network size={16} className="-rotate-90" />
        </Tool>
      )}
    </div>
  )
}

function Tool({ label, disabled, onClick, className, children }: { label: string; disabled?: boolean; onClick: () => void; className?: string; children: ReactNode }) {
  return (
    <button type="button" title={label} aria-label={label} disabled={disabled} onClick={onClick} className={cx('flex size-8 cursor-pointer items-center justify-center rounded-ui text-fg-2 hover:bg-line hover:text-fg disabled:pointer-events-none disabled:opacity-35 pointer-coarse:size-11', className)}>
      {children}
    </button>
  )
}
