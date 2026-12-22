import { useRef, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useDialog } from './a11y'

/** Something that takes the whole of a small screen until it is closed. */
export function FullScreen({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  useDialog(box, onClose)
  return createPortal(
    <div ref={box} role="dialog" aria-modal="true" aria-label={label} tabIndex={-1} className="fixed inset-0 z-40 bg-bg pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)]">
      {children}
    </div>,
    document.body,
  )
}
