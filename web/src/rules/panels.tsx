/** The panel beside the canvas: what a node does, or what to add. */
import { CopyPlus, Plus, Search, Split, Trash2, X } from 'lucide-react'
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { DEFAULT_MAX_WAIT_SECS, type Provider, type ProviderUsage, type RuleGraph, type RuleNode, type RuleNodeKind } from '../api'
import { TOUCH } from '../components/a11y'
import { ModelSelect } from '../components/NewAgent'
import { shortLimits } from '../components/ProviderLimits'
import { Button, cx, Field, Input, Segmented, Select } from '../components/ui'
import { t } from '../i18n'
import { kindLabel } from '../providers'
import { nodeLabel, portLabel, Pulse, Tile } from './canvas'
import { portColor } from './colors'
import { canConnect, MAX_BRANCHES, MAX_NODES, MAX_WEIGHT, ports, share, wireOf } from './graph'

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

/** Everything that can go on the canvas, by provider, with a search. */
export function Palette({ g, providers, title, from, onAdd, onLink, onClose }: PaletteProps) {
  const [q, setQ] = useState('')
  const box = useRef<HTMLDivElement>(null)
  const words = q.trim().toLowerCase()
  const has = (s: string) => s.toLowerCase().includes(words)
  const full = g.nodes.length >= MAX_NODES
  const here = from ? g.nodes.filter((n) => canConnect(g, from, n.id) && has(nodeLabel(n, providers))) : []
  const groups = full
    ? []
    : providers
        .map((p) => {
          const models = p.models.filter((m) => has(m) || has(p.name))
          return { p, models }
        })
        .filter((x) => x.models.length > 0 || !words)
  // Any model id works, also one the provider does not list.
  const own = full || !words ? [] : providers.filter((p) => !has(p.name) && !p.models.some((m) => m.toLowerCase() === words))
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
        {!full && has(t('rules.split')) && (
          <Group title={t('rules.flow')}>
            <Item icon={<Tile small n={{ type: 'split', weights: [], on_limit: 'next' }} providers={providers} />} title={t('rules.split')} sub={t('rules.splitHelp')} onClick={() => onAdd({ type: 'split', weights: [1, 1], on_limit: 'next' })} />
          </Group>
        )}
        {groups.map(({ p, models }) => (
          <Group key={p.id} title={p.name} note={p.name === kindLabel(p.kind) ? undefined : kindLabel(p.kind)}>
            {models.map((m) => (
              <Item key={m} mono icon={<Tile small n={{ type: 'model', credential_id: p.id, model: m }} providers={providers} />} title={m} onClick={() => onAdd({ type: 'model', credential_id: p.id, model: m })} />
            ))}
            {models.length === 0 && <p className="px-2 py-1.5 text-[12.5px] text-fg-3">{t('rules.typeId')}</p>}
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

function Item({ icon, title, sub, mono, onClick }: { icon: ReactNode; title: string; sub?: string; mono?: boolean; onClick: () => void }) {
  return (
    <button type="button" data-item onClick={onClick} className="flex w-full cursor-pointer items-center gap-3 rounded-ui px-2 py-1.5 text-left hover:bg-line focus-visible:bg-line pointer-coarse:py-2.5">
      {icon}
      <span className="min-w-0 flex-1">
        <span className={cx('block truncate text-[13px]', mono && 'font-mono')}>{title}</span>
        {sub && <span className="block text-[11.5px] leading-snug text-fg-3">{sub}</span>}
      </span>
      <Plus size={14} aria-hidden className="shrink-0 text-fg-3" />
    </button>
  )
}

export interface InspectorProps {
  g: RuleGraph
  n: RuleNode
  providers: Provider[]
  load?: ProviderUsage['load']
  readOnly: boolean
  /** `kept`: for a split whose branches changed, the old index of each. `key`: edits that undo together. */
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
      title={n.type === 'model' ? t('common.model') : nodeLabel(n, p.providers)}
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
      <fieldset disabled={readOnly} className="flex min-w-0 flex-col gap-5 disabled:[&_:is(input,select)]:border-line-strong disabled:[&_:is(input,select)]:opacity-80">
        {n.type === 'start' && (
          <>
            <p className="text-[13px] leading-relaxed text-fg-2">{t('rules.startHelp')}</p>
            <Next {...p} port="out" label={t('rules.first')} />
          </>
        )}
        {n.type === 'model' && <ModelForm {...p} n={n} />}
        {n.type === 'split' && <SplitForm {...p} n={n} />}
      </fieldset>
    </SidePanel>
  )
}

const NEW = 'new'

/** Where an output leads. */
function Next({ g, n, providers, port, label, hint, onLink, onExtend }: InspectorProps & { port: string; label?: string; hint?: ReactNode }) {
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
    <Select aria-label={label ? undefined : `${t('rules.branch', { n: Number(port) + 1 })}: ${t('rules.next')}`} value={to} onChange={(e) => (e.target.value === NEW ? onExtend(port) : onLink(port, e.target.value || null))}>
      <option value="">{t('rules.nowhere')}</option>
      {names.map((x) => (
        <option key={x.id} value={x.id}>
          {x.name}
        </option>
      ))}
      <option value={NEW}>{t('rules.newNode')}</option>
    </Select>
  )
  if (!label) return select
  return (
    <label className="flex min-w-0 flex-col gap-2">
      <span className="flex items-center gap-2 text-[13px] text-fg-2">
        <span aria-hidden className="size-2 rounded-full" style={{ background: portColor(port) }} />
        {label}
      </span>
      {select}
      {!to && hint && <span className="text-[12px] leading-relaxed text-fg-3">{hint}</span>}
    </label>
  )
}

function ModelForm(p: InspectorProps & { n: Extract<RuleNode, { type: 'model' }> }) {
  const { n, providers, onChange, load } = p
  const provider = providers.find((x) => x.id === n.credential_id)
  const limits = provider ? shortLimits(provider.limits) : []
  return (
    <>
      <Field label={t('common.provider')}>
        <Select value={provider ? n.credential_id : ''} onChange={(e) => onChange({ type: 'model', credential_id: e.target.value, model: providers.find((x) => x.id === e.target.value)?.models[0] ?? '' }, null)}>
          {!provider && (
            <option value="" disabled>
              {t('rules.noProvider')}
            </option>
          )}
          {providers.map((x) => (
            <option key={x.id} value={x.id}>
              {x.name}
            </option>
          ))}
        </Select>
      </Field>
      <Field group label={t('common.model')}>
        <ModelSelect provider={provider} value={n.model} onChange={(model) => onChange({ type: 'model', credential_id: n.credential_id, model }, `model:${n.id}`)} />
      </Field>
      {provider && (
        <div className="flex items-center justify-between gap-3 rounded-ui border border-line px-3 py-2 text-[12.5px]">
          <span className="min-w-0">
            <span className="block text-[11.5px] text-fg-3">{t('col.limits')}</span>
            {limits.join(' · ') || t('rules.noLimits')}
          </span>
          <Pulse load={load} />
        </div>
      )}
      <Next {...p} port="fail" label={t('rules.whenFails')} hint={t('rules.failHint')} />
      <Next {...p} port="limit" label={t('rules.whenFull')} hint={t('rules.limitHint', { n: provider?.limits.max_wait_secs ?? DEFAULT_MAX_WAIT_SECS })} />
    </>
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
                <Next {...p} port={id} />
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
              <input type="range" min={1} max={MAX_WEIGHT} value={n.weights[i]} onChange={(e) => weigh(i, Number(e.target.value))} aria-label={`${t('rules.branch', { n: i + 1 })}: ${t('rules.weight')}`} className="h-1 min-w-0 flex-1 cursor-pointer accent-run disabled:opacity-60" />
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
      <Field group label={t('rules.branchFull')} hint={t(n.on_limit === 'next' ? 'rules.branchNextHint' : 'rules.branchWaitHint')}>
        <Segmented
          label={t('rules.branchFull')}
          className="w-full [&>button]:flex-1"
          options={[
            { id: 'next', label: t('rules.branchNext') },
            { id: 'wait', label: t('rules.branchWait') },
          ]}
          value={n.on_limit}
          onChange={(on_limit) => onChange({ type: 'split', weights: n.weights, on_limit }, null)}
        />
      </Field>
    </>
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
