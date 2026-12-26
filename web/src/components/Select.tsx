/** The panel's own dropdowns: a list to pick from (`Select`) and a text field with suggestions (`SuggestInput`). Both can be searched by typing. */
import { Check, ChevronDown, Search } from 'lucide-react'
import { memo, useCallback, useId, useLayoutEffect, useMemo, useRef, useState, type InputHTMLAttributes, type KeyboardEvent, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { t } from '../i18n'
import { TOUCH } from './a11y'
import { popupBox, usePlaced } from './popup'
import { cx, field } from './ui'

export interface Option<T extends string = string> {
  value: T
  label: string
  /** Said after the label, fainter; it is searched too. */
  hint?: string
  icon?: ReactNode
  /** Options of one group stand together under its name. */
  group?: string
  disabled?: boolean
}

/** A list longer than this shows its search field; a shorter one shows it once someone types. */
const SHORT = 5

/** Case, accents and half-typed Korean syllables do not matter: "하" finds "한국어". */
const plain = (s: string) => s.normalize('NFKD').replace(/[\u0300-\u036f]/g, '').toLowerCase()

/** The options that have every word of the search in them. */
function search<O extends Option>(options: O[], q: string): O[] {
  const words = plain(q).split(/\s+/).filter(Boolean)
  if (!words.length) return options
  return options.filter((o) => {
    const text = plain(`${o.label} ${o.hint ?? ''} ${o.group ?? ''}`)
    return words.every((w) => text.includes(w))
  })
}

/** The index an arrow, Page or Home/End key moves to among options, past those that cannot be picked. */
function step(options: Option[], at: number, key: string): number | null {
  const open = options.flatMap((o, i) => (o.disabled ? [] : [i]))
  if (!open.length) return null
  const here = open.indexOf(at)
  switch (key) {
    case 'ArrowDown':
      return open[(here + 1) % open.length]
    case 'ArrowUp':
      return open[here <= 0 ? open.length - 1 : here - 1]
    case 'PageDown':
      return open[Math.min(open.length - 1, Math.max(0, here) + 8)]
    case 'PageUp':
      return open[Math.max(0, here - 8)]
    case 'Home':
      return open[0]
    case 'End':
      return open[open.length - 1]
  }
  return null
}

const optionId = (list: string, i: number) => `${list}-${i}`

/** Scrolls the list to an option. Only the list: scrollIntoView would move the page under it too. */
function reveal(list: HTMLElement | null | undefined, id: string, at: number) {
  const el = list?.querySelector<HTMLElement>(`#${CSS.escape(optionId(id, at))}`)
  if (!el || !list) return
  const top = el.offsetTop
  if (top < list.scrollTop) list.scrollTop = at === 0 ? 0 : top - 4
  else if (top + el.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = top + el.offsetHeight - list.clientHeight + 4
}

/** Options are drawn this many at a time, more as the list is scrolled: a provider can have a thousand models. */
const BATCH = 100

/** One option. */
const Row = memo(function Row({ id, o, i, of, here, picked, mono, onAt, onPick }: { id: string; o: Option; i: number; of: number; here: boolean; picked: boolean; mono?: boolean; onAt: (i: number) => void; onPick: (o: Option) => void }) {
  return (
    <div
      id={id}
      role="option"
      aria-selected={picked}
      aria-setsize={of}
      aria-posinset={i + 1}
      aria-disabled={o.disabled || undefined}
      // The search field keeps the focus.
      onMouseDown={(e) => e.preventDefault()}
      onMouseMove={() => !here && !o.disabled && onAt(i)}
      onClick={() => !o.disabled && onPick(o)}
      className={cx('flex min-h-[30px] items-center gap-2.5 px-3 py-1.5 text-[13px] pointer-coarse:min-h-11 pointer-coarse:text-[15px]', o.disabled ? 'cursor-default text-fg-3' : 'cursor-pointer', here && 'bg-line/70')}
    >
      {o.icon}
      <span className={cx('min-w-0 flex-1 [overflow-wrap:anywhere]', mono && 'font-mono text-[12.5px]')}>
        {o.label}
        {o.hint && ' '}
        {o.hint && <span className="ml-1.5 font-sans text-[12px] text-fg-3">{o.hint}</span>}
      </span>
      <Check size={14} aria-hidden className={cx('shrink-0', !picked && 'invisible')} />
    </div>
  )
})

/** The options themselves, in their groups; the one at `at` is where the keyboard is. */
function List({ id, options, at, value, label, mono, onAt, onPick }: { id: string; options: Option[]; at: number; value?: string; label?: string; mono?: boolean; onAt: (i: number) => void; onPick: (o: Option) => void }) {
  const box = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => reveal(box.current, id, at), [id, at, options])
  // The rows keep the same function, so that moving among many redraws only two of them.
  const latest = useRef(onPick)
  useLayoutEffect(() => {
    latest.current = onPick
  })
  const pick = useCallback((o: Option) => latest.current(o), [])
  const groups: { name?: string; items: { o: Option; i: number }[] }[] = []
  const [count, setCount] = useState(BATCH)
  const drawn = Math.max(count, at + BATCH / 2)
  options.slice(0, drawn).forEach((o, i) => {
    const last = groups.at(-1)
    if (last && last.name === o.group) last.items.push({ o, i })
    else groups.push({ name: o.group, items: [{ o, i }] })
  })
  const rows = (items: { o: Option; i: number }[]) => items.map(({ o, i }) => <Row key={i} id={optionId(id, i)} o={o} i={i} of={options.length} here={i === at && !o.disabled} picked={o.value === value} mono={mono} onAt={onAt} onPick={pick} />)
  return (
    <div
      ref={box}
      onScroll={(e) => {
        const l = e.currentTarget
        if (drawn < options.length && l.scrollTop + 2 * l.clientHeight > l.scrollHeight) setCount(drawn + BATCH)
      }}
      id={id}
      role="listbox"
      aria-label={label}
      tabIndex={-1}
      className="relative min-h-0 flex-1 overflow-y-auto overscroll-contain py-1 outline-none"
    >
      {groups.map((g, i) =>
        g.name ? (
          <div key={i} role="group" aria-label={g.name}>
            <div aria-hidden className="label-caps px-3 pt-2 pb-1">
              {g.name}
            </div>
            {rows(g.items)}
          </div>
        ) : (
          rows(g.items)
        ),
      )}
    </div>
  )
}

export interface SelectProps<T extends string> {
  options: Option<T>[]
  value: T
  onChange: (value: T) => void
  /** Names the dropdown where no `Field` does. */
  label?: string
  /** Shown while `value` is none of the options. */
  placeholder?: string
  /** Shows the search field however few options there are: for lists that grow with what people add. */
  search?: boolean
  /** Lets people pick what they typed though no option has it; this names that option ("Use “x”"). */
  own?: (text: string) => string
  mono?: boolean
  size?: 'md' | 'sm'
  /** Without a field's border and size: `className` draws the button. */
  bare?: boolean
  disabled?: boolean
  className?: string
  title?: string
  /** What the button shows in place of the picked option. */
  children?: ReactNode
  'data-testid'?: string
}

/** A dropdown in the panel's own style. Typing searches it; arrows, Enter and Escape work as in any dropdown. */
export function Select<T extends string>(p: SelectProps<T>) {
  const { options, value, label, placeholder, mono, size = 'md', bare, disabled, className, title, children } = p
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  const id = useId()
  const picked = options.find((o) => o.value === value)
  const close = () => {
    setOpen(false)
    button.current?.focus({ preventScroll: true })
  }
  return (
    <>
      <button
        ref={button}
        type="button"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-label={label}
        title={title}
        disabled={disabled}
        data-testid={p['data-testid']}
        onClick={() => setOpen(true)}
        onKeyDown={(e) => {
          if (open || e.ctrlKey || e.metaKey || e.altKey) return
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') e.preventDefault()
          // A letter opens the list and lands in its search field, which has the focus by then.
          else if (e.key.length !== 1 || e.key === ' ') return
          setOpen(true)
        }}
        className={cx(
          'cursor-pointer text-left disabled:cursor-default',
          !bare && [field, 'flex min-w-0 items-center gap-2 aria-expanded:border-fg-2 disabled:opacity-60', size === 'md' ? 'h-[34px] pointer-coarse:h-11' : 'h-[30px] !px-2.5 !text-[13px] pointer-coarse:h-11', !/\bw-/.test(className ?? '') && 'w-full'].filter(Boolean).join(' '),
          className,
        )}
      >
        {children ?? (
          <>
            {picked?.icon}
            <span className={cx('min-w-0 flex-1 truncate', !picked && !bare && 'text-fg-3', mono && 'font-mono text-[13px]')}>{picked ? [picked.label, picked.hint].filter(Boolean).join(' · ') : (placeholder ?? t('common.choose'))}</span>
            <ChevronDown size={bare ? 12 : 15} aria-hidden className={cx('shrink-0', !bare && 'text-fg-2')} />
          </>
        )}
      </button>
      {open && <Popup {...p} id={id} anchor={button} onClose={close} />}
    </>
  )
}

/** The open list of a `Select`, over everything else until something is picked or it is dismissed. */
function Popup<T extends string>({ id, anchor, options, value, label, search: always, own, mono, onChange, onClose }: SelectProps<T> & { id: string; anchor: RefObject<HTMLElement | null>; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const [q, setQ] = useState('')
  const found = useMemo(() => {
    const typed = q.trim()
    const list: Option[] = search(options, q)
    return own && typed && !options.some((o) => o.value === typed) ? [...list, { value: typed, label: own(typed) }] : list
  }, [options, q, own])
  const [at, setAt] = useState(() => {
    const now = options.findIndex((o) => o.value === value && !o.disabled)
    return now >= 0 ? now : (step(options, -1, 'Home') ?? -1)
  })
  const searching = always || options.length > SHORT || q !== ''
  usePlaced(anchor, box)
  // A finger that opens the list wants the list, not the keyboard over it.
  useLayoutEffect(() => {
    const list = box.current?.querySelector<HTMLElement>('[role=listbox]')
    ;(matchMedia(TOUCH).matches ? list : input.current)?.focus({ preventScroll: true })
    // Only now that it is placed does the list have its height.
    reveal(list, id, at)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const pick = (o: Option) => {
    onClose()
    if (o.value !== value) onChange(o.value as T)
  }
  const keys = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return e.stopPropagation()
    if (e.key === 'Tab') return onClose() // The browser goes on from the button.
    // Nothing behind the list, such as the dialog it is in, hears these keys.
    e.stopPropagation()
    if (e.key === 'Escape') {
      e.preventDefault()
      return onClose()
    }
    if (e.key === 'Enter') {
      e.preventDefault()
      if (found[at] && !found[at].disabled) pick(found[at])
      return
    }
    // In a search, Home and End move in the text.
    const to = q && (e.key === 'Home' || e.key === 'End') ? null : step(found, at, e.key)
    if (to !== null) {
      e.preventDefault()
      setAt(to)
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) input.current?.focus({ preventScroll: true })
  }
  const active = found[at] ? optionId(id, at) : undefined
  return createPortal(
    // A press outside only shuts the list, whatever is under it. Nothing here reaches the row or dialog around the button.
    <div onClick={(e) => e.stopPropagation()} onMouseDown={(e) => e.stopPropagation()}>
      <div aria-hidden className="fixed inset-0 z-50" onClick={onClose} />
      <div ref={box} data-popup onKeyDown={keys} className={cx(popupBox, 'flex flex-col overflow-hidden')}>
        <div className={cx(searching ? 'flex shrink-0 items-center gap-2.5 border-b border-line px-3' : 'sr-only')}>
          <Search size={14} aria-hidden className="shrink-0 text-fg-3" />
          <input
            ref={input}
            role="combobox"
            aria-label={label ? `${label}: ${t('common.search')}` : t('common.search')}
            aria-expanded
            aria-controls={id}
            aria-autocomplete="list"
            aria-activedescendant={active}
            autoComplete="off"
            spellCheck={false}
            enterKeyHint="done"
            value={q}
            placeholder={t('common.search')}
            onChange={(e) => {
              setQ(e.target.value)
              setAt(step(search(options, e.target.value), -1, 'Home') ?? 0)
            }}
            className="h-[34px] w-full min-w-0 bg-transparent text-[13px] outline-none placeholder:text-fg-3 pointer-coarse:h-11"
          />
        </div>
        <List id={id} options={found} at={at} value={value} label={label} mono={mono} onAt={setAt} onPick={pick} />
        {found.length === 0 && (
          <p role="status" className="px-3 pt-1 pb-3 text-[13px] text-fg-3">
            {t('common.noMatch')}
          </p>
        )}
      </div>
    </div>,
    document.body,
  )
}

/** A text field that offers `options` below as you type in it. Anything can be typed; the options are only help. */
export function SuggestInput({ options, value, onChange, mono, bare, className, ...p }: Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange' | 'list'> & { options: string[]; value: string; onChange: (value: string) => void; mono?: boolean; bare?: boolean }) {
  const [open, setOpen] = useState(false)
  const [at, setAt] = useState(-1)
  const input = useRef<HTMLInputElement>(null)
  const id = useId()
  // A value picked before is a start, not a search: every option shows.
  const found = useMemo(() => {
    const all = options.map((x) => ({ value: x, label: x }))
    return options.includes(value) ? all : search(all, value)
  }, [options, value])
  const shown = open && found.length > 0
  const show = () => {
    setAt(-1)
    setOpen(true)
  }
  const pick = (o: Option) => {
    onChange(o.value)
    setOpen(false)
  }
  return (
    <>
      <input
        {...p}
        ref={input}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={shown}
        aria-controls={shown ? id : undefined}
        aria-activedescendant={shown && found[at] ? optionId(id, at) : undefined}
        autoComplete="off"
        spellCheck={false}
        value={value}
        onChange={(e) => {
          onChange(e.target.value)
          show()
        }}
        onClick={show}
        onBlur={() => setOpen(false)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault()
            if (!shown) return show()
            const to = step(found, at, e.key)
            if (to !== null) setAt(to)
          } else if (shown && e.key === 'Escape') {
            e.stopPropagation()
            setOpen(false)
          } else if (shown && e.key === 'Enter' && found[at]) {
            e.preventDefault()
            pick(found[at])
          }
        }}
        className={cx(!bare && [field, 'h-[34px] pointer-coarse:h-11'].join(' '), mono && 'font-mono text-[13px]', className)}
      />
      {shown && <Suggested id={id} anchor={input} options={found} at={at} value={value} onAt={setAt} onPick={pick} />}
    </>
  )
}

function Suggested({ anchor, ...list }: { id: string; anchor: RefObject<HTMLElement | null>; options: Option[]; at: number; value: string; onAt: (i: number) => void; onPick: (o: Option) => void }) {
  const box = useRef<HTMLDivElement>(null)
  usePlaced(anchor, box)
  return createPortal(
    <div ref={box} data-popup onClick={(e) => e.stopPropagation()} className={cx(popupBox, 'flex flex-col overflow-hidden')}>
      <List {...list} mono />
    </div>,
    document.body,
  )
}
