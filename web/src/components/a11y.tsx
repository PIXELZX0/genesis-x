/** What people who do not look at the screen need: page titles, spoken updates, and focus that stays put. */
import { useEffect, useRef, useState, type RefObject } from 'react'
import { useLocation } from 'react-router-dom'

let say: (text: string) => void = () => {}

/** Reads a short message out through the page's live region ("Approved"). */
export const announce = (text: string) => say(text)

/** The live region `announce` writes to; it also reads the title of each page you open. */
export function Announcer() {
  const [text, setText] = useState('')
  const { pathname } = useLocation()
  const first = useRef(true)
  useEffect(() => {
    // Cleared first, so the same words twice in a row are read twice.
    let timer: ReturnType<typeof setTimeout>
    say = (next) => {
      setText('')
      clearTimeout(timer)
      timer = setTimeout(() => setText(next), 60)
    }
    return () => {
      clearTimeout(timer)
      say = () => {}
    }
  }, [])
  useEffect(() => {
    // The browser reads the first page itself.
    if (first.current) {
      first.current = false
      return
    }
    // Pages set their title as they render, some once their data is in.
    const id = setTimeout(() => say(document.title.replace(/ · Genesis X$/, '')), 400)
    return () => clearTimeout(id)
  }, [pathname])
  return (
    <div role="status" aria-live="polite" className="sr-only">
      {text}
    </div>
  )
}

/** The browser tab's title while the caller is on the page. */
export function usePageTitle(title: string | undefined) {
  useEffect(() => {
    if (title) document.title = `${title} · Genesis X`
  }, [title])
}

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]), summary, iframe, [tabindex]:not([tabindex="-1"])'

/** Dialogs open now, the last on top: only that one answers Tab and Escape. */
const dialogs: symbol[] = []

/**
 * Keeps the keyboard inside a dialog while it is open: focus moves in, Tab goes round,
 * Escape closes the top one, and focus goes back where it was.
 */
export function useDialog(box: RefObject<HTMLElement | null>, onClose: () => void) {
  const close = useRef(onClose)
  close.current = onClose
  // Taken while the dialog first renders: a field in it with autoFocus moves focus before effects run.
  const [before] = useState(() => document.activeElement as HTMLElement | null)
  useEffect(() => {
    const el = box.current
    if (!el) return
    const me = Symbol()
    dialogs.push(me)
    // An autoFocus field inside has it already.
    if (!el.contains(document.activeElement)) el.focus({ preventScroll: true })
    const key = (e: KeyboardEvent) => {
      if (dialogs.at(-1) !== me) return
      if (e.key === 'Escape' && !e.isComposing) {
        e.stopPropagation()
        close.current()
        return
      }
      if (e.key !== 'Tab') return
      const items = [...el.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => x.offsetParent !== null)
      if (items.length === 0) return e.preventDefault()
      const first = items[0]
      const last = items[items.length - 1]
      const at = document.activeElement
      // A row's menu opens outside the dialog and handles its own keys.
      if (at instanceof HTMLElement && at.closest('[role=menu]')) return
      if (e.shiftKey && (at === first || at === el || !el.contains(at))) {
        e.preventDefault()
        last.focus()
      } else if (!e.shiftKey && (at === last || !el.contains(at))) {
        e.preventDefault()
        first.focus()
      }
    }
    window.addEventListener('keydown', key)
    return () => {
      window.removeEventListener('keydown', key)
      dialogs.splice(dialogs.indexOf(me), 1)
      // Once it is really gone: React's strict mode runs this and opens it again.
      requestAnimationFrame(() => !el.isConnected && before?.isConnected && before.focus({ preventScroll: true }))
    }
  }, [box, before])
}

/** Whether a media query matches now, kept up to date. */
export function useMedia(query: string) {
  const [on, setOn] = useState(() => matchMedia(query).matches)
  useEffect(() => {
    const m = matchMedia(query)
    const change = () => setOn(m.matches)
    change()
    m.addEventListener('change', change)
    return () => m.removeEventListener('change', change)
  }, [query])
  return on
}

/** A phone-sized window: the tab bar shows instead of the sidebar (Tailwind's `md`). */
export const PHONE = '(max-width: 767.98px)'
/** A finger rather than a mouse: Enter starts a new line, as in every phone's chat app. */
export const TOUCH = '(hover: none) and (pointer: coarse)'
