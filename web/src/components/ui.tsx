import { createPortal } from 'react-dom'
import { Ellipsis, X, Search } from 'lucide-react'
import { useEffect, useId, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type CSSProperties, type InputHTMLAttributes, type KeyboardEvent, type MouseEvent, type ReactNode, type TextareaHTMLAttributes } from 'react'
import { Link } from 'react-router-dom'
import { t, tr } from '../i18n'
import { announce, useDialog, usePageTitle } from './a11y'

export function cx(...c: (string | false | null | undefined)[]) {
  return c.filter(Boolean).join(' ')
}

type Variant = 'primary' | 'secondary' | 'ghost' | 'danger'
export function Button({ variant = 'secondary', size = 'md', icon, className, children, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: 'sm' | 'md'; icon?: ReactNode }) {
  return (
    <button
      data-gx="button"
      data-variant={variant}
      {...p}
      className={cx(
        'inline-flex items-center justify-center gap-2 rounded-ui font-medium whitespace-nowrap transition-colors disabled:opacity-50 disabled:pointer-events-none cursor-pointer',
        size === 'md' ? 'h-[34px] px-4 text-[14px] pointer-coarse:h-11' : 'h-7 px-2.5 text-[13px] pointer-coarse:h-10 pointer-coarse:px-3.5',
        variant === 'primary' && 'bg-ink text-on-ink hover:bg-ink/85',
        variant === 'secondary' && 'border border-line-strong hover:bg-surface',
        variant === 'ghost' && 'text-fg-2 hover:text-fg hover:bg-surface',
        variant === 'danger' && 'border border-err/50 text-err hover:bg-err/10',
        className,
      )}
    >
      {icon}
      {children}
    </button>
  )
}

export function IconButton({ className, children, ...p }: ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button {...p} aria-label={p['aria-label'] ?? p.title} className={cx('inline-flex h-[34px] w-[46px] pointer-coarse:h-11 items-center justify-center rounded-ui border border-line-strong hover:bg-surface cursor-pointer disabled:opacity-50', className)}>
      {children}
    </button>
  )
}

export const field = 'rounded-ui border border-field bg-transparent px-3 text-[14px] placeholder:text-fg-3 focus:border-fg-2'

export function Input({ className, mono, ...p }: InputHTMLAttributes<HTMLInputElement> & { mono?: boolean }) {
  return <input data-gx="input" {...p} className={cx(field, 'h-[34px] w-full pointer-coarse:h-11', mono && 'font-mono text-[13px]', className)} />
}

export function Textarea({ className, ...p }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...p} className={cx(field, 'w-full py-2 leading-relaxed resize-y min-h-[88px]', className)} />
}

/** A slider, drawn as the rest of the panel; `track` fills it with something other than how far it is. */
export function Slider({ className, track, value, min = 0, max = 100, ...p }: Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'value' | 'min' | 'max'> & { value: number; min?: number; max?: number; track?: string }) {
  const at = max > min ? ((value - min) / (max - min)) * 100 : 0
  return <input {...p} type="range" value={value} min={min} max={max} className={cx('slider', className)} style={{ '--at': `${at}%`, '--track': track } as CSSProperties} />
}

/** Pressing the name of a dropdown goes to it, as with any field, rather than open it. */
function toDropdown(e: MouseEvent<HTMLLabelElement>) {
  const control = e.currentTarget.control
  if (!(control instanceof HTMLButtonElement) || control.role !== 'combobox' || (e.target as Element).closest('a, button, input, textarea')) return
  e.preventDefault()
  control.focus()
}

/** A named field. With `group` it holds several controls (choices, a value with its buttons) rather than one input. */
export function Field({ label, hint, children, className, group }: { label: ReactNode; hint?: ReactNode; children: ReactNode; className?: string; group?: boolean }) {
  const id = useId()
  if (group)
    return (
      <div role="group" aria-labelledby={id} className={cx('flex min-w-0 flex-col gap-2', className)}>
        <span id={id} className="text-[13px] text-fg-2">
          {label}
        </span>
        {children}
        {hint && <span className="text-[12px] text-fg-3">{hint}</span>}
      </div>
    )
  return (
    <label onClick={toDropdown} className={cx('flex min-w-0 flex-col gap-2', className)}>
      <span className="text-[13px] text-fg-2">{label}</span>
      {children}
      {hint && <span className="text-[12px] text-fg-3">{hint}</span>}
    </label>
  )
}

export function SearchBox({ value, onChange, placeholder, className }: { value: string; onChange: (v: string) => void; placeholder: string; className?: string }) {
  return (
    <div className={cx('relative min-w-0 max-md:w-full', className)}>
      <Search size={15} aria-hidden className="absolute left-3 top-1/2 -translate-y-1/2 text-fg-3" />
      <Input type="search" enterKeyHint="search" aria-label={placeholder} value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} className="pl-9" />
    </div>
  )
}

export const statusColor: Record<string, string> = {
  running: 'bg-ok',
  online: 'bg-ok',
  active: 'bg-run',
  queued: 'bg-run',
  creating: 'bg-warn',
  pending: 'bg-warn',
  waiting: 'bg-warn',
  error: 'bg-err',
  failed: 'bg-err',
  offline: 'bg-idle',
  stopped: 'bg-idle',
  idle: 'bg-idle',
}

/** A status as a colour. Where no words stand beside it, give it a `label`: colour alone tells some people nothing. */
export function Dot({ status, className, label }: { status: string; className?: string; label?: string }) {
  return (
    <span title={label} className={cx('inline-block size-[7px] shrink-0 rounded-full', statusColor[status] ?? 'bg-idle', className)}>
      {label && <span className="sr-only">{label}</span>}
    </span>
  )
}

export function Status({ status, label }: { status: string; label?: string }) {
  return (
    <span className="inline-flex items-center gap-2 font-mono text-[12px] text-fg-2">
      <Dot status={status} />
      {label ?? tr('status', status)}
    </span>
  )
}

export function Tag({ children, tone, className }: { children: ReactNode; tone?: 'warn' | 'err' | 'ok'; className?: string }) {
  return (
    <span
      className={cx(
        'inline-flex h-[22px] items-center rounded-[4px] border px-2 font-mono text-[11.5px] whitespace-nowrap',
        tone === 'warn' ? 'border-warn/50 text-warn' : tone === 'err' ? 'border-err/50 text-err' : tone === 'ok' ? 'border-ok/50 text-ok' : 'border-line-strong text-fg-2',
        className,
      )}
    >
      {children}
    </span>
  )
}

export function Panel({ title, action, children, className, bodyClass }: { title?: ReactNode; action?: ReactNode; children: ReactNode; className?: string; bodyClass?: string }) {
  return (
    <section data-gx="panel" className={cx('overflow-hidden rounded-ui border border-line bg-sunken', className)}>
      {title && (
        <header className="flex min-h-[38px] items-center justify-between gap-3 border-b border-line bg-surface/60 px-4">
          <h2 className="label-caps">{title}</h2>
          {action}
        </header>
      )}
      <div className={bodyClass}>{children}</div>
    </section>
  )
}

export function PageHeader({ title, subtitle, crumbs, actions, status, picture }: { title: ReactNode; subtitle?: ReactNode; crumbs?: { label: string; to?: string; onClick?: () => void }[]; actions?: ReactNode; status?: ReactNode; picture?: ReactNode }) {
  usePageTitle(typeof title === 'string' ? title : undefined)
  const titles = (
    <div className="min-w-0">
      {crumbs && (
        <nav aria-label={t('nav.breadcrumb')} className="mb-1.5 flex min-w-0 items-center gap-2 text-[13px] text-fg-3">
          {crumbs.map((c, i) => (
            <span key={i} className={cx('flex items-center gap-2', i > 0 && 'min-w-0')}>
              {i > 0 && <span aria-hidden>›</span>}
              {c.onClick ? (
                <button type="button" className="hit cursor-pointer whitespace-nowrap hover:text-fg-2" onClick={c.onClick}>
                  {c.label}
                </button>
              ) : (
                <span aria-current={i === crumbs.length - 1 ? 'page' : undefined} className={cx('truncate', i === crumbs.length - 1 && 'text-fg-2')}>
                  {c.label}
                </span>
              )}
            </span>
          ))}
        </nav>
      )}
      <div className="flex items-center gap-3">
        <h1 className="truncate text-[24px] font-semibold tracking-tight">{title}</h1>
        {status}
      </div>
      {subtitle && <p className="mt-1 text-[14px] text-fg-2">{subtitle}</p>}
    </div>
  )
  return (
    <div data-gx="page-header" className="flex flex-col items-stretch gap-4 md:flex-row md:items-start md:justify-between md:gap-6">
      {picture ? (
        <div className="flex min-w-0 items-center gap-4">
          {picture}
          {titles}
        </div>
      ) : (
        titles
      )}
      {actions && <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>}
    </div>
  )
}

export function Tabs<T extends string>({ tabs, value, onChange, label }: { tabs: { id: T; label: string }[]; value: T; onChange: (t: T) => void; label?: string }) {
  const list = useRef<HTMLDivElement>(null)
  // On a phone the tabs slide sideways; the open one is always in view.
  useEffect(() => {
    const box = list.current
    const el = box?.querySelector<HTMLElement>('[aria-selected=true]')
    if (box && el) box.scrollLeft = el.offsetLeft - (box.clientWidth - el.offsetWidth) / 2
  }, [value])
  // Arrows move between tabs and Enter opens one, so passing over a tab never leaves a form half filled in.
  const move = (e: KeyboardEvent<HTMLDivElement>) => {
    const items = [...(list.current?.querySelectorAll<HTMLElement>('[role=tab]') ?? [])]
    const to = nextIndex(e.key, items.indexOf(document.activeElement as HTMLElement), items.length, 'x')
    if (to === null) return
    e.preventDefault()
    items[to].focus()
  }
  return (
    <div ref={list} role="tablist" aria-label={label ?? t('common.sections')} onKeyDown={move} className="slide-x relative -mx-4 flex gap-6 border-b border-line px-4 md:mx-0 md:px-0">
      {tabs.map((x) => (
        <button
          key={x.id}
          type="button"
          role="tab"
          aria-selected={value === x.id}
          tabIndex={value === x.id ? 0 : -1}
          onClick={() => onChange(x.id)}
          className={cx('shrink-0 cursor-pointer border-b-2 pb-2.5 text-[14px] whitespace-nowrap focus-visible:outline-offset-[-2px] pointer-coarse:pt-2.5', value === x.id ? 'border-ink text-fg' : 'border-transparent text-fg-2 hover:text-fg')}
        >
          {x.label}
        </button>
      ))}
    </div>
  )
}

/** Where an arrow, Home or End moves focus among `n` items, or null for any other key. */
function nextIndex(key: string, at: number, n: number, axis: 'x' | 'y') {
  if (n === 0) return null
  if (key === (axis === 'x' ? 'ArrowRight' : 'ArrowDown')) return (at + 1) % n
  if (key === (axis === 'x' ? 'ArrowLeft' : 'ArrowUp')) return (at - 1 + n) % n
  if (key === 'Home') return 0
  if (key === 'End') return n - 1
  return null
}

export function Segmented<T extends string>({ options, value, onChange, className, label }: { options: { id: T; label: string }[]; value: T; onChange: (v: T) => void; className?: string; label?: string }) {
  return (
    <div role="group" aria-label={label} className={cx('slide-x inline-flex max-w-full rounded-ui border border-line p-[3px]', className)}>
      {options.map((o) => (
        <button
          key={o.id}
          type="button"
          aria-pressed={value === o.id}
          onClick={() => onChange(o.id)}
          className={cx('cursor-pointer rounded-[4px] px-3 py-1 text-[13px] whitespace-nowrap focus-visible:outline-offset-[-2px] pointer-coarse:min-h-9 max-md:flex-1', value === o.id ? 'bg-line text-fg' : 'text-fg-2 hover:text-fg')}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

/** A switch. `label` says what it turns on, for people who hear it without the text beside it. */
export function Toggle({ checked, onChange, disabled, label }: { checked: boolean; onChange: (v: boolean) => void; disabled?: boolean; label: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cx('hit h-[20px] w-[34px] shrink-0 cursor-pointer rounded-full border transition-colors disabled:cursor-default disabled:opacity-50', checked ? 'border-ink bg-ink' : 'border-field bg-transparent')}
    >
      <span className={cx('absolute top-[2px] size-[14px] rounded-full transition-all', checked ? 'left-[16px] bg-on-ink' : 'left-[2px] bg-fg-2')} />
    </button>
  )
}

/** A checkbox's box, drawn only: for a row that is the checkbox itself (`role="checkbox"`). */
export function Tick({ checked }: { checked: boolean }) {
  return (
    <span aria-hidden className={cx('flex size-[18px] shrink-0 items-center justify-center rounded-[3px] border', checked ? 'border-ink bg-ink text-on-ink' : 'border-field')}>
      {checked && (
        <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3.5">
          <path d="M5 12l5 5L20 7" />
        </svg>
      )}
    </span>
  )
}

export function Checkbox({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button type="button" role="checkbox" aria-checked={checked} aria-label={label} onClick={() => onChange(!checked)} className="hit cursor-pointer rounded-[3px]">
      <Tick checked={checked} />
    </button>
  )
}

/** The frame of every dialog: in the middle of a wide window, a sheet from the bottom of a phone. */
export function Sheet({ role = 'dialog', labelledBy, describedBy, width, onClose, children }: { role?: 'dialog' | 'alertdialog'; labelledBy: string; describedBy?: string; width: number; onClose: () => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  useDialog(box, onClose)
  // In a portal, so a modal opened inside a form never submits that form.
  return createPortal(
    <div className="fixed inset-0 z-50 flex items-end justify-center bg-black/60 pt-10 md:items-center md:p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={box}
        data-gx="dialog"
        role={role}
        aria-modal="true"
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        tabIndex={-1}
        className="flex max-h-full w-full flex-col rounded-t-[20px] border border-b-0 border-line-strong bg-surface shadow-2xl md:w-(--w) md:rounded-[10px] md:border-b"
        style={{ '--w': `${width}px` } as CSSProperties}
      >
        {children}
      </div>
    </div>,
    document.body,
  )
}

export function Modal({ title, subtitle, onClose, children, footer, width = 520 }: { title: string; subtitle?: string; onClose: () => void; children: ReactNode; footer?: ReactNode; width?: number }) {
  const id = useId()
  return (
    <Sheet labelledBy={`${id}t`} describedBy={subtitle ? `${id}s` : undefined} width={width} onClose={onClose}>
      <div className="flex items-start justify-between gap-4 border-b border-line px-5 pt-5 pb-4 md:px-6">
        <div className="min-w-0">
          <h2 id={`${id}t`} className="text-[17px] font-semibold break-words">
            {title}
          </h2>
          {subtitle && (
            <p id={`${id}s`} className="mt-1 text-[13px] text-fg-2">
              {subtitle}
            </p>
          )}
        </div>
        <button type="button" onClick={onClose} aria-label={t('common.close')} className="hit mt-0.5 shrink-0 cursor-pointer text-fg-2 hover:text-fg">
          <X size={18} aria-hidden />
        </button>
      </div>
      <div className={cx('flex flex-col gap-4 overflow-y-auto overscroll-contain px-5 py-5 md:px-6', !footer && 'pb-[max(1.25rem,env(safe-area-inset-bottom))]')}>{children}</div>
      {footer && <div className="flex flex-wrap justify-end gap-2 border-t border-line px-5 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] md:px-6">{footer}</div>}
    </Sheet>
  )
}

export function ErrorText({ error }: { error: unknown }) {
  if (!error) return null
  return <p role="alert" className="rounded-ui border border-err/40 bg-err/10 px-3 py-2 text-[13px] text-err">{error instanceof Error ? error.message : String(error)}</p>
}

export function Empty({ icon, title, children }: { icon?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 px-6 py-14 text-center">
      {icon && <div aria-hidden className="mb-1 text-fg-3">{icon}</div>}
      <p className="text-[14px] font-medium">{title}</p>
      {children && <div className="max-w-md text-[13px] text-fg-2">{children}</div>}
    </div>
  )
}

export function Meter({ value, warn = 0.8 }: { value: number; warn?: number }) {
  const v = Math.max(0, Math.min(1, value))
  return (
    <div aria-hidden className="h-1 w-full rounded-full bg-line">
      <div className={cx('h-1 rounded-full', v >= warn ? 'bg-warn' : 'bg-fg-2')} style={{ width: `${v * 100}%` }} />
    </div>
  )
}

/**
 * A table that stays readable in a narrow space: there each row turns into a card, with every value
 * beside its column's name (the `.table-box` rules in index.css). The names and the roles that
 * `display: block` would take away are filled in from the header, so pages write plain rows.
 */
export function Table({ children, label, className }: { children: ReactNode; label?: string; className?: string }) {
  const ref = useRef<HTMLTableElement>(null)
  useLayoutEffect(() => {
    const table = ref.current
    if (!table) return
    const mark = () => {
      const heads = [...(table.tHead?.rows[0]?.cells ?? [])]
      heads.forEach((h) => h.setAttribute('role', 'columnheader'))
      for (const section of [table.tHead, ...table.tBodies]) section?.setAttribute('role', 'rowgroup')
      for (const row of table.rows) row.setAttribute('role', 'row')
      for (const body of table.tBodies)
        for (const row of body.rows) {
          const whole = row.cells.length === 1
          ;[...row.cells].forEach((cell, i) => {
            cell.setAttribute('role', 'cell')
            const name = heads[i]?.hasAttribute('data-unlabelled') ? '' : (heads[i]?.textContent?.trim() ?? '')
            const act = !name && i > 0 && !!cell.querySelector('button, a')
            set(cell, 'data-lead', i === 0 && !whole ? '' : null)
            set(cell, 'data-label', i > 0 && name && cell.childNodes.length > 0 ? name : null)
            set(cell, 'data-actions', act ? (cell.querySelectorAll('button, a').length === 1 && cell.querySelector('[aria-haspopup=menu]') ? 'menu' : '') : null)
          })
        }
    }
    mark()
    const seen = new MutationObserver(mark)
    seen.observe(table, { childList: true, subtree: true, characterData: true })
    return () => seen.disconnect()
  }, [])
  return (
    <div className="table-box">
      <table ref={ref} role="table" aria-label={label} className={cx('w-full table-fixed', className)}>
        {children}
      </table>
    </div>
  )
}

function set(el: Element, name: string, value: string | null) {
  if (value === null) el.removeAttribute(name)
  else if (el.getAttribute(name) !== value) el.setAttribute(name, value)
}

/**
 * The link (or button) that opens a row, in the cell that names it: the way in for the keyboard and
 * screen readers. The row may keep its own onClick for the mouse. With `cover` it fills the
 * `.fill-row` around it instead, for cards that are not table rows.
 */
export function RowLink({ to, onClick, children, className, cover, ...p }: { to?: string; onClick?: () => void; children: ReactNode; className?: string; cover?: boolean; 'data-testid'?: string }) {
  const c = cx('row-link cursor-pointer text-left', cover ? 'row-cover' : 'hit', className)
  const press = (e: MouseEvent) => {
    e.stopPropagation()
    onClick?.()
  }
  return to ? (
    <Link {...p} to={to} onClick={press} className={c}>
      {children}
    </Link>
  ) : (
    <button {...p} type="button" onClick={press} className={c}>
      {children}
    </button>
  )
}

/** A column's name. A column of buttons has none to show; it is named for screen readers only. */
export function Th({ children, className }: { children?: ReactNode; className?: string }) {
  return (
    <th scope="col" data-unlabelled={children ? undefined : ''} className={cx('h-[38px] border-b border-line bg-surface/60 px-4 text-left font-mono text-[11px] font-normal tracking-[0.06em] text-fg-3 uppercase whitespace-nowrap', className)}>
      {children ?? <span className="sr-only">{t('common.actions')}</span>}
    </th>
  )
}

export function Td({ children, className }: { children?: ReactNode; className?: string }) {
  return <td className={cx('h-[48px] border-b border-line px-4 text-[14px]', className)}>{children}</td>
}

/**
 * Copies text to the clipboard. The Clipboard API exists only in secure contexts (HTTPS or localhost),
 * so a panel opened at http://<address> falls back to a selected textarea and the copy command.
 */
export async function copyText(text: string): Promise<boolean> {
  if (window.isSecureContext && navigator.clipboard) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Denied: try the fallback.
    }
  }
  const ta = document.createElement('textarea')
  ta.value = text
  ta.setAttribute('readonly', '')
  ta.style.position = 'fixed'
  ta.style.top = '0'
  ta.style.left = '0'
  ta.style.opacity = '0'
  // Inside an open <dialog>, only its own subtree can take focus and selection.
  const host = (document.activeElement?.closest('dialog') as HTMLElement | null) ?? document.body
  host.appendChild(ta)
  ta.focus()
  ta.select()
  let ok = false
  try {
    ok = document.execCommand('copy')
  } catch {
    ok = false
  }
  ta.remove()
  return ok
}

/** Selects the text inside an element, for copying by hand when copying failed. */
function selectContents(el: HTMLElement) {
  const range = document.createRange()
  range.selectNodeContents(el)
  const sel = window.getSelection()
  sel?.removeAllRanges()
  sel?.addRange(range)
}

/** A copy button that says whether it worked; on failure the text is selected for Ctrl+C. */
export function CopyButton({ value, target, className, children }: { value: string; target?: () => HTMLElement | null; className?: string; children?: ReactNode }) {
  const [state, setState] = useState<'idle' | 'copied' | 'manual'>('idle')
  useEffect(() => {
    if (state === 'idle') return
    const id = setTimeout(() => setState('idle'), state === 'copied' ? 1500 : 4000)
    return () => clearTimeout(id)
  }, [state])
  async function copy() {
    if (await copyText(value)) {
      setState('copied')
      announce(t('common.copied'))
    } else {
      announce(t('common.copyManual'))
      const el = target?.()
      if (el) selectContents(el)
      setState('manual')
    }
  }
  if (children !== undefined) {
    return (
      <button type="button" title={state === 'copied' ? t('common.copied') : state === 'manual' ? t('common.copyManual') : undefined} className={className} onClick={copy}>
        {state === 'copied' ? t('common.copied') : children}
      </button>
    )
  }
  return (
    <Button size="sm" variant="ghost" className={className} onClick={copy}>
      {state === 'copied' ? t('common.copied') : state === 'manual' ? t('common.copyManual') : t('common.copy')}
    </Button>
  )
}

export function Copyable({ value }: { value: string }) {
  const code = useRef<HTMLElement>(null)
  return (
    <div className="flex items-center gap-2 rounded-ui border border-line-strong bg-bg px-3 py-2">
      <code ref={code} className="min-w-0 flex-1 font-mono text-[12.5px] break-all whitespace-pre-wrap text-fg">{value}</code>
      <CopyButton value={value} target={() => code.current} className="shrink-0" />
    </div>
  )
}

export type MenuItem = { label: ReactNode; onClick: () => void; danger?: boolean; disabled?: boolean; title?: string }

/** A row's "…" menu. It opens in a portal, so a panel that clips its content (`overflow-hidden`)
 * never cuts it off, and above the button when there is no room below. */
export function RowMenu({ items, width = 170, label }: { items: (MenuItem | false | null | undefined)[]; width?: number; label?: string }) {
  const [at, setAt] = useState<{ top: number; left: number } | null>(null)
  const button = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLDivElement>(null)
  const shown = items.filter((i): i is MenuItem => !!i)
  const place = () => {
    const r = button.current?.getBoundingClientRect()
    if (!r) return
    const h = menu.current?.offsetHeight ?? 0
    const below = r.bottom + 6
    const up = h > 0 && below + h > window.innerHeight - 8 && r.top - 6 - h >= 8
    setAt({ top: up ? r.top - 6 - h : below, left: Math.min(Math.max(8, r.right - width), window.innerWidth - width - 8) })
  }
  const shut = () => {
    setAt(null)
    button.current?.focus({ preventScroll: true })
  }
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const all = [...(menu.current?.querySelectorAll<HTMLElement>('[role=menuitem]') ?? [])]
    const to = nextIndex(e.key, all.indexOf(document.activeElement as HTMLElement), all.length, 'y')
    if (to !== null) {
      e.preventDefault()
      all[to].focus()
    } else if (e.key === 'Escape' || e.key === 'Tab') {
      // Only the menu closes, not the dialog it may be in.
      e.preventDefault()
      e.stopPropagation()
      shut()
    }
  }
  // Measured once it is on the page, then moved above the button if it would run off the bottom.
  useLayoutEffect(() => {
    if (!at) return
    place()
    menu.current?.querySelector<HTMLElement>('[role=menuitem]')?.focus({ preventScroll: true })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [!!at])
  useEffect(() => {
    if (!at) return
    const outside = (e: globalThis.MouseEvent) => {
      const n = e.target as Node
      if (!menu.current?.contains(n) && !button.current?.contains(n)) setAt(null)
    }
    const close = (e: Event) => !(e.target instanceof Node && menu.current?.contains(e.target)) && setAt(null)
    window.addEventListener('mousedown', outside)
    window.addEventListener('resize', close)
    window.addEventListener('scroll', close, true)
    return () => {
      window.removeEventListener('mousedown', outside)
      window.removeEventListener('resize', close)
      window.removeEventListener('scroll', close, true)
    }
  }, [at])
  if (shown.length === 0) return null
  const item = 'block w-full cursor-pointer px-3 py-1.5 text-left text-[13px] hover:bg-line/50 focus-visible:bg-line/50 focus-visible:outline-none pointer-coarse:min-h-11 pointer-coarse:text-[15px]'
  return (
    <>
      <button
        ref={button}
        type="button"
        aria-label={label ?? t('common.more')}
        aria-haspopup="menu"
        aria-expanded={!!at}
        onClick={() => (at ? setAt(null) : setAt({ top: -9999, left: -9999 }))}
        className="hit z-[2] cursor-pointer text-fg-2 hover:text-fg"
      >
        <Ellipsis size={16} aria-hidden />
      </button>
      {at &&
        createPortal(
          <div ref={menu} role="menu" aria-label={label ?? t('common.more')} onKeyDown={keys} className="fixed z-50 rounded-ui border border-line-strong bg-surface py-1 shadow-xl" style={{ top: at.top, left: at.left, width }}>
            {shown.map((m, i) => (
              <button key={i} type="button" role="menuitem" tabIndex={-1} aria-disabled={m.disabled} title={m.title} className={cx(item, m.danger && 'text-err', m.disabled && '!cursor-default opacity-50')} onClick={() => m.disabled || (shut(), m.onClick())}>
                {m.label}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  )
}
