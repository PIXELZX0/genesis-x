import { createPortal } from 'react-dom'
import { ChevronDown, Ellipsis, X, Search } from 'lucide-react'
import { useEffect, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes, type TextareaHTMLAttributes } from 'react'
import { t, tr } from '../i18n'

export function cx(...c: (string | false | null | undefined)[]) {
  return c.filter(Boolean).join(' ')
}

type Variant = 'primary' | 'secondary' | 'ghost' | 'danger'
export function Button({ variant = 'secondary', size = 'md', icon, className, children, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: 'sm' | 'md'; icon?: ReactNode }) {
  return (
    <button
      {...p}
      className={cx(
        'inline-flex items-center justify-center gap-2 rounded-ui font-medium whitespace-nowrap transition-colors disabled:opacity-50 disabled:pointer-events-none cursor-pointer',
        size === 'md' ? 'h-[34px] px-4 text-[14px]' : 'h-7 px-2.5 text-[13px]',
        variant === 'primary' && 'bg-ink text-on-ink hover:bg-white/85',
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
    <button {...p} className={cx('inline-flex h-[34px] w-[46px] items-center justify-center rounded-ui border border-line-strong hover:bg-surface cursor-pointer disabled:opacity-50', className)}>
      {children}
    </button>
  )
}

const field = 'w-full rounded-ui border border-line-strong bg-transparent px-3 text-[14px] outline-none placeholder:text-fg-3 focus:border-fg-2'

export function Input({ className, mono, ...p }: InputHTMLAttributes<HTMLInputElement> & { mono?: boolean }) {
  return <input {...p} className={cx(field, 'h-[34px]', mono && 'font-mono text-[13px]', className)} />
}

export function Textarea({ className, ...p }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...p} className={cx(field, 'py-2 leading-relaxed resize-y min-h-[88px]', className)} />
}

export function Select({ className, children, ...p }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <div className={cx('relative', className?.match(/\bw-\[[^\]]+\]/)?.[0] ?? 'w-full')}>
      <select {...p} className={cx(field, 'h-[34px] appearance-none pr-9 [&>option]:bg-surface', className?.replace(/\bw-\[[^\]]+\]/, ''))}>
        {children}
      </select>
      <ChevronDown size={15} className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-fg-2" />
    </div>
  )
}

export function Field({ label, hint, children, className }: { label: string; hint?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <label className={cx('flex flex-col gap-2', className)}>
      <span className="text-[13px] text-fg-2">{label}</span>
      {children}
      {hint && <span className="text-[12px] text-fg-3">{hint}</span>}
    </label>
  )
}

export function SearchBox({ value, onChange, placeholder, className }: { value: string; onChange: (v: string) => void; placeholder: string; className?: string }) {
  return (
    <div className={cx('relative', className)}>
      <Search size={15} className="absolute left-3 top-1/2 -translate-y-1/2 text-fg-3" />
      <Input value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} className="pl-9" />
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

export function Dot({ status, className }: { status: string; className?: string }) {
  return <span className={cx('inline-block size-[7px] shrink-0 rounded-full', statusColor[status] ?? 'bg-idle', className)} />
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
    <section className={cx('overflow-hidden rounded-ui border border-line bg-[#0e0e0e]', className)}>
      {title && (
        <header className="flex h-[38px] items-center justify-between border-b border-line bg-surface/60 px-4">
          <span className="label-caps">{title}</span>
          {action}
        </header>
      )}
      <div className={bodyClass}>{children}</div>
    </section>
  )
}

export function PageHeader({ title, subtitle, crumbs, actions, status, picture }: { title: ReactNode; subtitle?: ReactNode; crumbs?: { label: string; to?: string; onClick?: () => void }[]; actions?: ReactNode; status?: ReactNode; picture?: ReactNode }) {
  const titles = (
    <div className="min-w-0">
      {crumbs && (
        <div className="mb-1.5 flex items-center gap-2 text-[13px] text-fg-3">
          {crumbs.map((c, i) => (
            <span key={i} className="flex items-center gap-2">
              {i > 0 && <span>›</span>}
              {c.onClick ? (
                <button className="cursor-pointer hover:text-fg-2" onClick={c.onClick}>
                  {c.label}
                </button>
              ) : (
                <span className={i === crumbs.length - 1 ? 'text-fg-2' : ''}>{c.label}</span>
              )}
            </span>
          ))}
        </div>
      )}
      <div className="flex items-center gap-3">
        <h1 className="truncate text-[24px] font-semibold tracking-tight">{title}</h1>
        {status}
      </div>
      {subtitle && <p className="mt-1 text-[14px] text-fg-2">{subtitle}</p>}
    </div>
  )
  return (
    <div className="flex items-start justify-between gap-6">
      {picture ? (
        <div className="flex min-w-0 items-center gap-4">
          {picture}
          {titles}
        </div>
      ) : (
        titles
      )}
      {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
    </div>
  )
}

export function Tabs<T extends string>({ tabs, value, onChange }: { tabs: { id: T; label: string }[]; value: T; onChange: (t: T) => void }) {
  return (
    <div className="flex gap-6 border-b border-line">
      {tabs.map((t) => (
        <button key={t.id} onClick={() => onChange(t.id)} className={cx('-mb-px cursor-pointer border-b-2 pb-2.5 text-[14px]', value === t.id ? 'border-ink text-fg' : 'border-transparent text-fg-2 hover:text-fg')}>
          {t.label}
        </button>
      ))}
    </div>
  )
}

export function Segmented<T extends string>({ options, value, onChange, className }: { options: { id: T; label: string }[]; value: T; onChange: (v: T) => void; className?: string }) {
  return (
    <div className={cx('inline-flex rounded-ui border border-line p-[3px]', className)}>
      {options.map((o) => (
        <button key={o.id} type="button" onClick={() => onChange(o.id)} className={cx('cursor-pointer rounded-[4px] px-3 py-1 text-[13px]', value === o.id ? 'bg-raised text-fg' : 'text-fg-2 hover:text-fg')}>
          {o.label}
        </button>
      ))}
    </div>
  )
}

export function Toggle({ checked, onChange, disabled }: { checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cx('relative h-[18px] w-[30px] shrink-0 cursor-pointer rounded-full transition-colors disabled:opacity-50', checked ? 'bg-ink' : 'bg-line-strong')}
    >
      <span className={cx('absolute top-[2px] size-[14px] rounded-full transition-all', checked ? 'left-[14px] bg-on-ink' : 'left-[2px] bg-fg-3')} />
    </button>
  )
}

export function Checkbox({ checked, onChange }: { checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <button type="button" onClick={() => onChange(!checked)} className={cx('flex size-[16px] cursor-pointer items-center justify-center rounded-[3px] border', checked ? 'border-ink bg-ink text-on-ink' : 'border-line-strong')}>
      {checked && (
        <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3.5">
          <path d="M5 12l5 5L20 7" />
        </svg>
      )}
    </button>
  )
}

export function Modal({ title, subtitle, onClose, children, footer, width = 520 }: { title: string; subtitle?: string; onClose: () => void; children: ReactNode; footer?: ReactNode; width?: number }) {
  useEffect(() => {
    const h = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  }, [onClose])
  // In a portal, so a modal opened inside a form never submits that form.
  return createPortal(
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="flex max-h-full flex-col rounded-[8px] border border-line-strong bg-surface shadow-2xl" style={{ width }}>
        <div className="flex items-start justify-between border-b border-line px-6 pt-5 pb-4">
          <div>
            <h2 className="text-[17px] font-semibold">{title}</h2>
            {subtitle && <p className="mt-1 text-[13px] text-fg-2">{subtitle}</p>}
          </div>
          <button onClick={onClose} className="cursor-pointer text-fg-2 hover:text-fg">
            <X size={18} />
          </button>
        </div>
        <div className="flex flex-col gap-4 overflow-y-auto px-6 py-5">{children}</div>
        {footer && <div className="flex justify-end gap-2 border-t border-line px-6 py-4">{footer}</div>}
      </div>
    </div>,
    document.body,
  )
}

export function ErrorText({ error }: { error: unknown }) {
  if (!error) return null
  return <p className="rounded-ui border border-err/40 bg-err/10 px-3 py-2 text-[13px] text-err">{error instanceof Error ? error.message : String(error)}</p>
}

export function Empty({ icon, title, children }: { icon?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 px-6 py-14 text-center">
      {icon && <div className="mb-1 text-fg-3">{icon}</div>}
      <p className="text-[14px] font-medium">{title}</p>
      {children && <div className="max-w-md text-[13px] text-fg-2">{children}</div>}
    </div>
  )
}

export function Meter({ value, warn = 0.8 }: { value: number; warn?: number }) {
  const v = Math.max(0, Math.min(1, value))
  return (
    <div className="h-1 w-full rounded-full bg-line">
      <div className={cx('h-1 rounded-full', v >= warn ? 'bg-warn' : 'bg-fg-2')} style={{ width: `${v * 100}%` }} />
    </div>
  )
}

export function Th({ children, className }: { children?: ReactNode; className?: string }) {
  return <th className={cx('h-[38px] border-b border-line bg-surface/60 px-4 text-left font-mono text-[11px] font-normal tracking-[0.06em] text-fg-3 uppercase whitespace-nowrap', className)}>{children}</th>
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
    } else {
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

export type MenuItem = { label: ReactNode; onClick: () => void; danger?: boolean }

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
  // Measured once it is on the page, then moved above the button if it would run off the bottom.
  useLayoutEffect(() => {
    if (at) place()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [!!at])
  useEffect(() => {
    if (!at) return
    const outside = (e: MouseEvent) => {
      const n = e.target as Node
      if (!menu.current?.contains(n) && !button.current?.contains(n)) setAt(null)
    }
    const close = (e: Event) => !(e.target instanceof Node && menu.current?.contains(e.target)) && setAt(null)
    const key = (e: KeyboardEvent) => e.key === 'Escape' && setAt(null)
    window.addEventListener('mousedown', outside)
    window.addEventListener('keydown', key)
    window.addEventListener('resize', close)
    window.addEventListener('scroll', close, true)
    return () => {
      window.removeEventListener('mousedown', outside)
      window.removeEventListener('keydown', key)
      window.removeEventListener('resize', close)
      window.removeEventListener('scroll', close, true)
    }
  }, [at])
  if (shown.length === 0) return null
  const item = 'block w-full cursor-pointer px-3 py-1.5 text-left text-[13px] hover:bg-line/50'
  return (
    <>
      <button
        ref={button}
        type="button"
        aria-label={label ?? t('common.more')}
        aria-haspopup="menu"
        aria-expanded={!!at}
        onClick={() => (at ? setAt(null) : setAt({ top: -9999, left: -9999 }))}
        className="cursor-pointer text-fg-3 hover:text-fg"
      >
        <Ellipsis size={16} />
      </button>
      {at &&
        createPortal(
          <div ref={menu} role="menu" className="fixed z-50 rounded-ui border border-line-strong bg-surface py-1 shadow-xl" style={{ top: at.top, left: at.left, width }}>
            {shown.map((m, i) => (
              <button key={i} type="button" role="menuitem" className={cx(item, m.danger && 'text-err')} onClick={() => (setAt(null), m.onClick())}>
                {m.label}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  )
}
