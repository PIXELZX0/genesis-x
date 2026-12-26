/** The panel beside the canvas: what a node does, or what to add. */
import { useMutation } from '@tanstack/react-query'
import { CopyPlus, Plus, Search, Signpost, Split, Trash2, X } from 'lucide-react'
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { chatProviders, firstModel, DEFAULT_MAX_WAIT_SECS, post, type Provider, type ProviderUsage, type RuleGraph, type RuleNode, type RuleNodeKind } from '../api'
import { TOUCH } from '../components/a11y'
import { ModelSelect } from '../components/NewAgent'
import { shortLimits } from '../components/ProviderLimits'
import { Select, SuggestInput } from '../components/Select'
import { useSuggestedModels } from '../components/suggested'
import { Button, cx, ErrorText, Field, Input, Segmented, Slider, Textarea } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { providerLabel } from '../providers'
import { nodeLabel, portLabel, Pulse, Tile } from './canvas'
import { portColor } from './colors'
import { canConnect, MAX_BRANCHES, MAX_INSTRUCTIONS, MAX_NODES, MAX_ROUTE_DESCRIPTION, MAX_ROUTE_NAME, MAX_WEIGHT, ports, share, wireOf } from './graph'

type RouterKind = Extract<RuleNodeKind, { type: 'router' }>

/** A router to start from: TypeSafe's model if there is one, and the routes most rules want. */
function newRouter(providers: Provider[]): RouterKind | null {
  const all = providers.filter((p) => p.decides)
  const p = all.find((x) => x.kind === 'typesafe') ?? all.find((x) => x.decision_model) ?? all[0]
  if (!p) return null
  return {
    type: 'router',
    credential_id: p.id,
    model: p.decision_model ?? '',
    instructions: '',
    routes: [
      { name: t('rules.sampleHard'), description: t('rules.sampleHardFor') },
      { name: t('rules.sampleEasy'), description: t('rules.sampleEasyFor') },
    ],
    min_probability: 0,
    on_limit: 'next',
  }
}

export function SidePanel({ title, icon, onClose, children, footer }: { title: string; icon?: ReactNode; onClose: () => void; children: ReactNode; footer?: ReactNode }) {
  const id = useId()
  return (
    <aside
      aria-labelledby={id}
      className="rule-panel absolute z-20 flex flex-col overflow-hidden border-line-strong bg-surface/95 shadow-2xl backdrop-blur-md max-md:inset-x-0 max-md:bottom-0 max-md:max-h-[56%] max-md:rounded-t-[20px] max-md:border-t md:top-3 md:right-3 md:max-h-[calc(100%-1.5rem)] md:w-[336px] md:rounded-card md:border"
    >
      <header className="flex shrink-0 items-center gap-3 border-b border-line px-4 py-3">
        {icon}
        <h2 id={id} className="min-w-0 flex-1 truncate text-[14px] font-medium">
          {title}
        </h2>
        <button type="button" onClick={onClose} aria-label={t('common.close')} className="hit shrink-0 cursor-pointer text-fg-2 hover:text-fg">
          <X size={16} aria-hidden />
        </button>
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto overscroll-contain px-4 py-4">{children}</div>
      {footer && <footer className="flex shrink-0 gap-2 border-t border-line px-4 py-3">{footer}</footer>}
    </aside>
  )
}

export interface PaletteProps {
  g: RuleGraph
  providers: Provider[]
  title: string
  /** The node the new one follows, which existing nodes can be connected to as well. */
  from?: string
  onAdd: (kind: RuleNodeKind) => void
  onLink: (to: string) => void
  onClose: () => void
}

/** The most models listed at once of each provider; the search finds the rest. */
const SHOWN = 40

/** Everything that can go on the canvas, by provider, with a search. */
export function Palette({ g, providers, title, from, onAdd, onLink, onClose }: PaletteProps) {
  const [q, setQ] = useState('')
  const box = useRef<HTMLDivElement>(null)
  const words = q.trim().toLowerCase()
  const has = (s: string) => s.toLowerCase().includes(words)
  const full = g.nodes.length >= MAX_NODES
  const here = from ? g.nodes.filter((n) => canConnect(g, from, n.id) && has(nodeLabel(n, providers))) : []
  const chat = chatProviders(providers)
  const router = newRouter(providers)
  const flow = (['split', 'router'] as const).filter((k) => !full && has(t(`rules.${k}`)))
  const groups = full
    ? []
    : chat
        .map((p) => {
          const models = p.models.filter((m) => has(m) || has(p.name))
          return { p, models: models.slice(0, SHOWN), more: Math.max(0, models.length - SHOWN) }
        })
        .filter((x) => x.models.length > 0 || !words)
  // Any model id works, also one the provider does not list.
  const own = full || !words ? [] : chat.filter((p) => !has(p.name) && !p.models.some((m) => m.toLowerCase() === words))
  const move = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Enter') return
    if (e.nativeEvent.isComposing) return
    const items = [...(box.current?.querySelectorAll<HTMLElement>('[data-item]') ?? [])]
    const at = items.indexOf(document.activeElement as HTMLElement)
    if (e.key === 'Enter') {
      if (at >= 0) return
      e.preventDefault()
      return items[0]?.click()
    }
    e.preventDefault()
    items[Math.min(items.length - 1, Math.max(0, at + (e.key === 'ArrowDown' ? 1 : -1)))]?.focus()
  }
  return (
    <SidePanel title={title} onClose={onClose}>
      <div ref={box} onKeyDown={move} className="flex flex-col gap-4">
        <div className="relative">
          <Search size={15} aria-hidden className="absolute top-1/2 left-3 -translate-y-1/2 text-fg-3" />
          <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t('rules.search')} aria-label={t('rules.search')} className="pl-9" autoFocus={!matchMedia(TOUCH).matches} />
        </div>
        {full && <p className="text-[12.5px] text-fg-2">{t('rules.full', { n: MAX_NODES })}</p>}
        {flow.length > 0 && (
          <Group title={t('rules.flow')}>
            {flow.includes('split') && <Item icon={<Tile small n={{ type: 'split', weights: [], on_limit: 'next' }} providers={providers} />} title={t('rules.split')} sub={t('rules.splitHelp')} onClick={() => onAdd({ type: 'split', weights: [1, 1], on_limit: 'next' })} />}
            {flow.includes('router') && (
              <Item
                icon={<Tile small n={router ?? { type: 'router', credential_id: '', model: '', instructions: '', routes: [], min_probability: 0, on_limit: 'next' }} providers={providers} />}
                title={t('rules.router')}
                sub={t(router ? 'rules.routerHelp' : 'rules.routerNone')}
                onClick={router ? () => onAdd(router) : undefined}
              />
            )}
          </Group>
        )}
        {groups.map(({ p, models, more }) => (
          <Group key={p.id} title={p.name} note={p.name === providerLabel(p) ? undefined : providerLabel(p)}>
            {models.map((m) => (
              <Item key={m} mono icon={<Tile small n={{ type: 'model', credential_id: p.id, model: m }} providers={providers} />} title={m} onClick={() => onAdd({ type: 'model', credential_id: p.id, model: m })} />
            ))}
            {models.length === 0 && <p className="px-2 py-1.5 text-[12.5px] text-fg-3">{t('rules.typeId')}</p>}
            {more > 0 && <p className="px-2 py-1.5 text-[12.5px] text-fg-3">{t('rules.moreModels', { n: more })}</p>}
          </Group>
        ))}
        {own.length > 0 && (
          <Group title={t('rules.useId', { id: q.trim() })}>
            {own.map((p) => (
              <Item key={p.id} icon={<Tile small n={{ type: 'model', credential_id: p.id, model: q }} providers={providers} />} title={p.name} onClick={() => onAdd({ type: 'model', credential_id: p.id, model: q.trim() })} />
            ))}
          </Group>
        )}
        {here.length > 0 && (
          <Group title={t('rules.here')}>
            {here.map((n) => (
              <Item key={n.id} icon={<Tile small n={n} providers={providers} />} title={nodeLabel(n, providers)} onClick={() => onLink(n.id)} />
            ))}
          </Group>
        )}
      </div>
    </SidePanel>
  )
}

function Group({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  const id = useId()
  return (
    <section aria-labelledby={id}>
      <h3 id={id} className="mb-1 flex items-baseline gap-2 px-2 text-[12px] text-fg-2">
        <span className="truncate">{title}</span>
        {note && <span className="shrink-0 text-[11px] text-fg-3">{note}</span>}
      </h3>
      <div className="flex flex-col">{children}</div>
    </section>
  )
}

function Item({ icon, title, sub, mono, onClick }: { icon: ReactNode; title: string; sub?: string; mono?: boolean; onClick?: () => void }) {
  return (
    <button type="button" data-item={onClick && ''} disabled={!onClick} onClick={onClick} className="flex disabled:pointer-events-none disabled:[&>:first-child]:opacity-40 w-full cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5 text-left hover:bg-line focus-visible:bg-line pointer-coarse:py-2.5">
      {icon}
      <span className="min-w-0 flex-1">
        <span className={cx('block truncate text-[13px]', mono && 'font-mono')}>{title}</span>
        {sub && <span className="block text-[11.5px] leading-snug text-fg-3">{sub}</span>}
      </span>
      {onClick && <Plus size={14} aria-hidden className="shrink-0 text-fg-3" />}
    </button>
  )
}

export interface InspectorProps {
  g: RuleGraph
  n: RuleNode
  providers: Provider[]
  load?: ProviderUsage['load']
  readOnly: boolean
  /** `kept`: for a split or router whose branches changed, the old index of each. `key`: edits that undo together. */
  onChange: (kind: RuleNodeKind, key: string | null, kept?: (number | null)[]) => void
  onLink: (port: string, to: string | null) => void
  onExtend: (port: string) => void
  onDuplicate: () => void
  onRemove: () => void
  onClose: () => void
}

/** What the picked node does, with the same wires as the canvas for those who do not drag. */
export function Inspector(p: InspectorProps) {
  const { n, readOnly } = p
  return (
    <SidePanel
      title={n.type === 'model' ? t('common.model') : t(`rules.${n.type}`)}
      icon={<Tile small n={n} providers={p.providers} />}
      onClose={p.onClose}
      footer={
        !readOnly &&
        n.type !== 'start' && (
          <>
            <Button size="sm" icon={<CopyPlus size={14} />} disabled={p.g.nodes.length >= MAX_NODES} onClick={p.onDuplicate}>
              {t('rules.duplicate')}
            </Button>
            <Button size="sm" variant="danger" icon={<Trash2 size={14} />} onClick={p.onRemove} className="ml-auto">
              {t('common.delete')}
            </Button>
          </>
        )
      }
    >
      <fieldset disabled={readOnly} className="flex min-w-0 flex-col gap-5 disabled:[&_:is(input,[role=combobox])]:border-line-strong disabled:[&_:is(input,[role=combobox])]:opacity-80">
        {n.type === 'start' && (
          <>
            <p className="text-[13px] leading-relaxed text-fg-2">{t('rules.startHelp')}</p>
            <Next {...p} port="out" label={t('rules.first')} />
          </>
        )}
        {n.type === 'model' && <ModelForm {...p} n={n} />}
        {n.type === 'split' && <SplitForm {...p} n={n} />}
        {n.type === 'router' && <RouterForm {...p} n={n} />}
      </fieldset>
    </SidePanel>
  )
}

const NEW = 'new'

/** Where an output leads. Without a `label` to show, it is read out as `name`. */
function Next({ g, n, providers, port, label, name, hint, onLink, onExtend }: InspectorProps & { port: string; label?: string; name?: string; hint?: ReactNode }) {
  const to = wireOf(g, n.id, port)?.to ?? ''
  const names = useMemo(() => {
    const seen = new Map<string, number>()
    return g.nodes
      .filter((x) => canConnect(g, n.id, x.id))
      .map((x) => {
        const name = nodeLabel(x, providers)
        const nth = (seen.get(name) ?? 0) + 1
        seen.set(name, nth)
        return { id: x.id, name: nth > 1 ? `${name} (${nth})` : name }
      })
  }, [g, n.id, providers])
  const select = (
    <Select
      search
      label={label ? undefined : `${name}: ${t('rules.next')}`}
      value={to}
      onChange={(id) => (id === NEW ? onExtend(port) : onLink(port, id || null))}
      options={[{ value: '', label: t('rules.nowhere') }, ...names.map((x) => ({ value: x.id, label: x.name })), { value: NEW, label: t('rules.newNode') }]}
    />
  )
  if (!label) return select
  return (
    <Field
      hint={!to && hint}
      label={
        <span className="flex items-center gap-2">
          <span aria-hidden className="size-2 rounded-full" style={{ background: portColor(port) }} />
          {label}
        </span>
      }
    >
      {select}
    </Field>
  )
}

function ModelForm(p: InspectorProps & { n: Extract<RuleNode, { type: 'model' }> }) {
  const { n, onChange, load } = p
  const providers = chatProviders(p.providers)
  const provider = providers.find((x) => x.id === n.credential_id)
  return (
    <>
      <Field label={t('common.provider')}>
        <Select
          search
          value={provider ? n.credential_id : ''}
          placeholder={t('rules.noProvider')}
          onChange={(id) => onChange({ type: 'model', credential_id: id, model: firstModel(providers.find((x) => x.id === id)) }, null)}
          options={providers.map((x) => ({ value: x.id, label: x.name }))}
        />
      </Field>
      <Field group label={t('common.model')}>
        <ModelSelect provider={provider} value={n.model} onChange={(model) => onChange({ type: 'model', credential_id: n.credential_id, model }, `model:${n.id}`)} />
      </Field>
      {provider && <Room provider={provider} load={load} />}
      <Next {...p} port="fail" label={t('rules.whenFails')} hint={t('rules.failHint')} />
      <Next {...p} port="limit" label={t('rules.whenFull')} hint={t('rules.limitHint', { n: provider?.limits.max_wait_secs ?? DEFAULT_MAX_WAIT_SECS })} />
    </>
  )
}

/** A provider's limits and its calls under way. */
function Room({ provider, load }: { provider: Provider; load?: ProviderUsage['load'] }) {
  return (
    <div className="flex items-center justify-between gap-3 rounded-ui border border-line px-3 py-2 text-[12.5px]">
      <span className="min-w-0">
        <span className="block text-[11.5px] text-fg-3">{t('col.limits')}</span>
        {shortLimits(provider.limits).join(' · ') || t('rules.noLimits')}
      </span>
      <Pulse load={load} />
    </div>
  )
}

/** What happens when the branch or route a conversation takes is at its limit. */
function AtLimit({ label, value, other, otherHint, waitHint, onChange }: { label: string; value: 'next' | 'wait'; other: string; otherHint: string; waitHint: string; onChange: (v: 'next' | 'wait') => void }) {
  return (
    <Field group label={label} hint={value === 'next' ? otherHint : waitHint}>
      <Segmented
        label={label}
        className="w-full [&>button]:flex-1"
        options={[
          { id: 'next', label: other },
          { id: 'wait', label: t('rules.branchWait') },
        ]}
        value={value}
        onChange={onChange}
      />
    </Field>
  )
}

function SplitForm(p: InspectorProps & { n: Extract<RuleNode, { type: 'split' }> }) {
  const { g, n, onChange, readOnly } = p
  const set = (weights: number[], key: string | null, kept?: (number | null)[]) => onChange({ type: 'split', weights, on_limit: n.on_limit }, key, kept)
  const weigh = (i: number, w: number) => set(n.weights.map((x, k) => (k === i ? Math.min(MAX_WEIGHT, Math.max(1, Math.floor(w) || 1)) : x)), `weight:${n.id}:${i}`)
  return (
    <>
      <div>
        <p className="text-[13px] leading-relaxed text-fg-2">{t('rules.splitHint')}</p>
        <div aria-hidden className="mt-3 flex h-2 gap-0.5 overflow-hidden rounded-full">
          {n.weights.map((_, i) => (
            <span key={i} className="rounded-[2px] bg-run transition-[width] duration-150" style={{ width: `${share(n.weights, i) * 100}%`, opacity: wireOf(g, n.id, String(i)) ? 1 - (i % 3) * 0.28 : 0.15 }} />
          ))}
        </div>
      </div>
      <div className="flex flex-col divide-y divide-line rounded-ui border border-line">
        {ports(n).map(({ id }, i) => (
          <div key={id} role="group" aria-label={t('rules.branch', { n: i + 1 })} className="flex flex-col gap-2.5 px-3 py-3">
            <div className="flex items-center gap-2">
              <div className="min-w-0 flex-1">
                <Next {...p} port={id} name={t('rules.branch', { n: i + 1 })} />
              </div>
              {!readOnly && (
                <button
                  type="button"
                  disabled={n.weights.length === 1}
                  onClick={() => set(n.weights.filter((_, k) => k !== i), null, n.weights.map((_, k) => k).filter((k) => k !== i))}
                  title={t('rules.removeBranch')}
                  aria-label={`${t('rules.branch', { n: i + 1 })}: ${t('rules.removeBranch')}`}
                  className="hit shrink-0 cursor-pointer text-fg-3 hover:text-err disabled:pointer-events-none disabled:opacity-30"
                >
                  <X size={14} />
                </button>
              )}
            </div>
            <div className="flex items-center gap-3">
              <Slider min={1} max={MAX_WEIGHT} value={n.weights[i]} onChange={(e) => weigh(i, Number(e.target.value))} aria-label={`${t('rules.branch', { n: i + 1 })}: ${t('rules.weight')}`} className="min-w-0 flex-1" />
              <Weight value={n.weights[i]} label={`${t('rules.weight')} ${i + 1}`} onChange={(w) => weigh(i, w)} />
              <span className="w-9 shrink-0 text-right font-mono text-[12px] text-fg-2">{portLabel(n, id)}</span>
            </div>
          </div>
        ))}
        {!readOnly && n.weights.length < MAX_BRANCHES && (
          <button type="button" onClick={() => set([...n.weights, 1], null, [...n.weights.map((_, i) => i), null])} className="flex w-full cursor-pointer items-center gap-2 px-3 py-2.5 text-[13px] text-fg-2 hover:text-fg">
            <Split size={14} className="rotate-90" /> {t('rules.addBranch')}
          </button>
        )}
      </div>
      <AtLimit label={t('rules.branchFull')} value={n.on_limit} other={t('rules.branchNext')} otherHint={t('rules.branchNextHint')} waitHint={t('rules.branchWaitHint')} onChange={(on_limit) => onChange({ type: 'split', weights: n.weights, on_limit }, null)} />
    </>
  )
}

function RouterForm(p: InspectorProps & { n: Extract<RuleNode, { type: 'router' }> }) {
  const { n, onChange, load, readOnly } = p
  const providers = p.providers.filter((x) => x.decides)
  const provider = providers.find((x) => x.id === n.credential_id)
  const suggested = useSuggestedModels(readOnly || !provider ? '' : provider.id, 'decision')
  const { id: _, x: _x, y: _y, ...kind } = n
  const set = (change: Partial<RouterKind>, key: string | null, kept?: (number | null)[]) => onChange({ ...kind, ...change }, key, kept)
  const setRoute = (i: number, change: Partial<RouterKind['routes'][number]>, key: string) => set({ routes: n.routes.map((r, k) => (k === i ? { ...r, ...change } : r)) }, `${key}:${n.id}:${i}`)
  const least = Math.round(n.min_probability * 100)
  return (
    <>
      <p className="text-[13px] leading-relaxed text-fg-2">{t('rules.routerHint')}</p>
      <Field label={t('common.provider')}>
        <Select
          search
          value={provider ? n.credential_id : ''}
          placeholder={t('rules.noProvider')}
          onChange={(id) => set({ credential_id: id, model: providers.find((x) => x.id === id)?.decision_model ?? '' }, null)}
          options={providers.map((x) => ({ value: x.id, label: x.name }))}
        />
      </Field>
      <Field label={t('common.model')} hint={t('rules.routerModelHint')}>
        <SuggestInput mono className="w-full" options={suggested?.models ?? []} value={n.model} onChange={(model) => set({ model }, `model:${n.id}`)} placeholder={provider?.decision_model ?? 'nimble'} />
      </Field>
      {provider && <Room provider={provider} load={load} />}
      <Field label={t('rules.question')} hint={t('rules.questionHint')}>
        <Textarea value={n.instructions} maxLength={MAX_INSTRUCTIONS} onChange={(e) => set({ instructions: e.target.value }, `question:${n.id}`)} placeholder={t('rules.questionPh')} className="min-h-[60px] text-[13px]" />
      </Field>
      <div className="flex flex-col divide-y divide-line rounded-ui border border-line">
        {n.routes.map((r, i) => {
          const nth = t('rules.route', { n: i + 1 })
          return (
            <div key={i} role="group" aria-label={nth} className="flex flex-col gap-2 px-3 py-3">
              <div className="flex items-center gap-2">
                <Input value={r.name} maxLength={MAX_ROUTE_NAME} onChange={(e) => setRoute(i, { name: e.target.value }, 'route')} placeholder={nth} aria-label={`${nth}: ${t('common.name')}`} className="min-w-0 flex-1" />
                {!readOnly && (
                  <button
                    type="button"
                    disabled={n.routes.length <= 2}
                    onClick={() => set({ routes: n.routes.filter((_, k) => k !== i) }, null, n.routes.map((_, k) => k).filter((k) => k !== i))}
                    title={t('rules.removeRoute')}
                    aria-label={`${nth}: ${t('rules.removeRoute')}`}
                    className="hit shrink-0 cursor-pointer text-fg-3 hover:text-err disabled:pointer-events-none disabled:opacity-30"
                  >
                    <X size={14} />
                  </button>
                )}
              </div>
              <Textarea value={r.description} maxLength={MAX_ROUTE_DESCRIPTION} onChange={(e) => setRoute(i, { description: e.target.value }, 'about')} placeholder={t('rules.routeFor')} aria-label={`${nth}: ${t('rules.routeFor')}`} className="min-h-[60px] text-[13px]" />
              <Next {...p} port={String(i)} name={nth} />
            </div>
          )
        })}
        {!readOnly && n.routes.length < MAX_BRANCHES && (
          <button type="button" onClick={() => set({ routes: [...n.routes, { name: '', description: '' }] }, null, [...n.routes.map((_, i) => i), null])} className="flex w-full cursor-pointer items-center gap-2 px-3 py-2.5 text-[13px] text-fg-2 hover:text-fg">
            <Signpost size={14} /> {t('rules.addRoute')}
          </button>
        )}
      </div>
      <Next {...p} port="else" label={t('rules.whenElse')} hint={t('rules.elseHint')} />
      <Field label={t('rules.least')} hint={least ? t('rules.leastHint', { n: least }) : t('rules.leastNone')}>
        <span className="flex items-center gap-3">
          <Slider min={0} max={95} step={5} value={least} onChange={(e) => set({ min_probability: Number(e.target.value) / 100 }, `least:${n.id}`)} className="min-w-0 flex-1" />
          <span className="w-10 shrink-0 text-right font-mono text-[12px] text-fg-2">{least}%</span>
        </span>
      </Field>
      <AtLimit label={t('rules.routeFull')} value={n.on_limit} other={t('rules.routeNext')} otherHint={t('rules.branchNextHint')} waitHint={t('rules.routeWaitHint')} onChange={(on_limit) => set({ on_limit }, null)} />
      {!readOnly && <TryRouter {...p} kind={kind} />}
    </>
  )
}

/** Where a router sends a message, before anything is saved. */
function TryRouter({ g, n, kind }: InspectorProps & { kind: RouterKind }) {
  const { org } = useOrg()
  const [text, setText] = useState('')
  const run = useMutation({
    mutationFn: async (router: RouterKind) => ({ ...(await post<{ probabilities: number[]; latency_ms: number }>(`/api/orgs/${org.id}/model-rules/try-router`, { router, text })), routes: router.routes }),
  })
  const r = run.data
  const ranked = r ? r.probabilities.map((_, i) => i).sort((a, b) => r.probabilities[b] - r.probabilities[a]) : []
  const best = ranked[0]
  const wired = (i: number) => !!wireOf(g, n.id, String(i))
  // As the server decides (runtime/models.rs).
  const sure = !!r && r.probabilities[best] >= kind.min_probability && wired(best)
  const goes = r && (!sure && wireOf(g, n.id, 'else') ? t('rules.else') : r.routes[ranked.find(wired) ?? best].name)
  // The answer comes up below what a phone's panel shows.
  const answer = useRef<HTMLDivElement>(null)
  useEffect(() => answer.current?.scrollIntoView({ block: 'nearest' }), [r])
  return (
    <div className="flex flex-col gap-2.5 rounded-ui border border-line px-3 py-3">
      <Field label={t('rules.try')}>
        <Textarea value={text} onChange={(e) => setText(e.target.value)} placeholder={t('rules.tryPh')} className="min-h-[60px] text-[13px]" />
      </Field>
      <Button size="sm" disabled={!text.trim() || run.isPending} onClick={() => run.mutate(kind)} className="self-start">
        {t(run.isPending ? 'rules.trying' : 'rules.tryRun')}
      </Button>
      <ErrorText error={run.error} />
      {r && !run.isPending && (
        <div ref={answer} role="status" className="flex scroll-mb-3 flex-col gap-1.5 text-[12.5px]">
          {r.routes.map((x, i) => (
            <div key={i} className={cx('flex items-center gap-2', i === best ? 'text-fg' : 'text-fg-2')}>
              <span className="w-24 shrink-0 truncate" title={x.name}>
                {x.name}
              </span>
              <span aria-hidden className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-line">
                <span className={cx('block h-full rounded-full bg-run', i !== best && 'opacity-45')} style={{ width: `${Math.min(1, r.probabilities[i]) * 100}%` }} />
              </span>
              <span className="w-9 shrink-0 text-right font-mono text-[12px]">{Math.round(r.probabilities[i] * 100)}%</span>
            </div>
          ))}
          <span className="text-fg-3">{t('rules.tryGoes', { name: goes ?? '', ms: r.latency_ms })}</span>
        </div>
      )}
    </div>
  )
}

/** A weight typed as a number; empty while a new one is typed. */
function Weight({ value, label, onChange }: { value: number; label: string; onChange: (w: number) => void }) {
  const [text, setText] = useState(String(value))
  useEffect(() => setText(String(value)), [value])
  return (
    <span className="w-14 shrink-0">
      <Input
        mono
        inputMode="numeric"
        aria-label={label}
        value={text}
        onChange={(e) => {
          const digits = e.target.value.replace(/\D/g, '').slice(0, 3)
          setText(digits)
          if (Number(digits) >= 1) onChange(Number(digits))
        }}
        onBlur={() => setText(String(value))}
        className="px-2 text-center"
      />
    </span>
  )
}
