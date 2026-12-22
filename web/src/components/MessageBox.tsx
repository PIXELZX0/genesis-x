import { ArrowUp, Square } from 'lucide-react'
import { useLayoutEffect, type KeyboardEvent, type RefObject, type TextareaHTMLAttributes } from 'react'
import { TOUCH } from './a11y'
import { cx } from './ui'

/** Whether a key press sends the message. On a phone Enter starts a new line and the button sends. */
export const sends = (e: KeyboardEvent) => e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing && (e.metaKey || e.ctrlKey || !matchMedia(TOUCH).matches)

/** The text of a message, growing with what is written up to part of the screen. */
export function MessageText({ box, className, value, ...p }: TextareaHTMLAttributes<HTMLTextAreaElement> & { box: RefObject<HTMLTextAreaElement | null>; value: string }) {
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    el.style.height = 'auto'
    el.style.height = `${el.scrollHeight}px`
  }, [value, box])
  return <textarea ref={box} rows={1} value={value} {...p} className={cx('block max-h-[36dvh] w-full resize-none bg-transparent text-[14px] leading-relaxed focus-visible:outline-none placeholder:text-fg-3', className)} />
}

/** The frame around a message being written; it shows the keyboard is in it. */
export const messageBox = 'rounded-[20px] border border-field bg-surface transition-colors focus-within:border-fg-2'

const round = 'ml-auto flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-full bg-ink text-on-ink disabled:cursor-default disabled:bg-line-strong disabled:text-fg-2 pointer-coarse:size-11'

export function SendButton({ label, title, disabled, onClick }: { label: string; title?: string; disabled?: boolean; onClick?: () => void }) {
  return (
    <button type={onClick ? 'button' : 'submit'} disabled={disabled} onClick={onClick} title={title} aria-label={label} data-testid="send" className={round}>
      <ArrowUp size={18} aria-hidden />
    </button>
  )
}

export function StopButton({ label, disabled, onClick }: { label: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button type="button" disabled={disabled} onClick={onClick} title={label} aria-label={label} data-testid="stop" className={round}>
      <Square size={13} fill="currentColor" aria-hidden />
    </button>
  )
}

/** A small round button beside the text: attach, dictate. */
export const roundTool = 'flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-full text-fg-2 hover:bg-raised hover:text-fg disabled:cursor-default pointer-coarse:size-11'
