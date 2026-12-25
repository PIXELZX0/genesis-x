/** Where a dropdown, a colour picker or a field's warning goes: beside what it belongs to, always on screen. */
import { useLayoutEffect, type RefObject } from 'react'

const GAP = 6
const EDGE = 8
/** The tallest a popup gets, and the widest unless its button is wider. */
const TALLEST = 360
const WIDEST = 420

/**
 * Puts `popup` under `anchor`, or over it when there is more room there, and keeps it there while the page
 * scrolls, the window changes or a phone's keyboard comes up. The popup keeps the width it opened with.
 */
export function usePlaced(anchor: RefObject<HTMLElement | null>, popup: RefObject<HTMLElement | null>, { fit }: { fit?: boolean } = {}) {
  useLayoutEffect(() => {
    const a = anchor.current
    const p = popup.current
    if (!a || !p) return
    let width = 0
    let up: boolean | undefined
    const place = () => {
      const r = a.getBoundingClientRect()
      const seen = window.visualViewport
      const page = document.documentElement.clientHeight
      const left = (seen?.offsetLeft ?? 0) + EDGE
      const right = (seen ? seen.offsetLeft + seen.width : window.innerWidth) - EDGE
      const top = (seen?.offsetTop ?? 0) + EDGE
      const bottom = (seen ? seen.offsetTop + seen.height : page) - EDGE
      if (!width) p.style.width = 'max-content'
      width ||= Math.min(Math.max(fit ? 0 : r.width, Math.min(p.offsetWidth, Math.max(WIDEST, r.width))), right - left)
      const under = bottom - r.bottom - GAP
      const over = r.top - GAP - top
      up ??= under < Math.min(p.scrollHeight, TALLEST) && over > under
      // With too little room on either side it covers its button rather than shrink to nothing.
      const tall = Math.min(TALLEST, Math.max(up ? over : under, Math.min(200, bottom - top)))
      p.style.width = `${width}px`
      p.style.maxHeight = `${tall}px`
      p.style.left = `${Math.max(left, Math.min(r.left, right - width))}px`
      const h = Math.min(p.offsetHeight, tall)
      // Over the button it hangs from its bottom edge, so it stays put while a search makes it shorter.
      p.style.top = up ? 'auto' : `${Math.max(top, Math.min(r.bottom + GAP, bottom - h))}px`
      p.style.bottom = up ? `${Math.max(page - bottom, Math.min(page - r.top + GAP, page - top - h))}px` : 'auto'
    }
    const again = () => {
      up = undefined
      p.style.maxHeight = ''
      place()
    }
    const scrolled = (e: Event) => !(e.target instanceof Node && p.contains(e.target)) && place()
    place()
    window.addEventListener('resize', again)
    window.addEventListener('scroll', scrolled, true)
    window.visualViewport?.addEventListener('resize', again)
    window.visualViewport?.addEventListener('scroll', place)
    return () => {
      window.removeEventListener('resize', again)
      window.removeEventListener('scroll', scrolled, true)
      window.visualViewport?.removeEventListener('resize', again)
      window.visualViewport?.removeEventListener('scroll', place)
    }
  }, [anchor, popup, fit])
}

export const popupBox = 'fixed z-50 rounded-ui border border-line-strong bg-surface shadow-xl'
