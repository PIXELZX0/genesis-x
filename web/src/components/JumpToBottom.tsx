import { ArrowDown } from 'lucide-react'
import { useEffect, useState, type RefObject } from 'react'
import { t } from '../i18n'

/**
 * The button back to the end of a chat, shown while the reader is further up. It goes
 * right after the scrolling element, above whatever follows it (the message box).
 */
export function JumpToBottom({ scroller, onJump }: { scroller: RefObject<HTMLDivElement | null>; onJump: () => void }) {
  const [away, setAway] = useState(false)

  useEffect(() => {
    const el = scroller.current
    if (!el) return
    const check = () => setAway(el.scrollHeight - el.scrollTop - el.clientHeight >= 80)
    check()
    el.addEventListener('scroll', check, { passive: true })
    // Another conversation may be shorter than the view, and then nothing scrolls.
    const seen = new ResizeObserver(check)
    seen.observe(el)
    if (el.firstElementChild) seen.observe(el.firstElementChild)
    return () => {
      el.removeEventListener('scroll', check)
      seen.disconnect()
    }
  }, [scroller])

  if (!away) return null
  return (
    <div className="relative z-10 h-0">
      <button
        type="button"
        title={t('chat.toBottom')}
        aria-label={t('chat.toBottom')}
        onClick={() => {
          onJump()
          const el = scroller.current
          if (el) el.scrollTop = el.scrollHeight
        }}
        className="absolute bottom-3 left-1/2 flex size-9 -translate-x-1/2 cursor-pointer items-center justify-center rounded-full border border-line-strong bg-raised text-fg shadow-xl hover:border-fg-3 pointer-coarse:size-11"
      >
        <ArrowDown size={18} aria-hidden />
      </button>
    </div>
  )
}
