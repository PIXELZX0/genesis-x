/** Any colour at all: a button that opens a field of shades, a slider of hues and the colour's code. */
import { useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { t } from '../i18n'
import { useDialog } from './a11y'
import { popupBox, usePlaced } from './popup'
import { Input, Slider, cx } from './ui'

/** Hue in degrees; saturation and value from 0 to 1. */
type Hsv = [h: number, s: number, v: number]

function toHsv(hex: string): Hsv {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
  const v = Math.max(r, g, b)
  const d = v - Math.min(r, g, b)
  const h = d === 0 ? 0 : v === r ? ((g - b) / d + 6) % 6 : v === g ? (b - r) / d + 2 : (r - g) / d + 4
  return [Math.round(h * 60) % 360, v ? d / v : 0, v]
}

function toHex([h, s, v]: Hsv) {
  const part = (n: number) => {
    const k = (n + h / 60) % 6
    return Math.round((v - v * s * Math.max(0, Math.min(k, 4 - k, 1))) * 255)
  }
  return `#${[5, 3, 1].map((n) => part(n).toString(16).padStart(2, '0')).join('')}`
}

const unit = (x: number) => Math.min(1, Math.max(0, x))
const HUES = 'linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00)'

export function ColorWell({ value, onChange, label, disabled, className, style, children }: { value: string; onChange: (hex: string) => void; label: string; disabled?: boolean; className?: string; style?: CSSProperties; children?: ReactNode }) {
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  return (
    <>
      <button ref={button} type="button" title={label} aria-label={label} aria-haspopup="dialog" aria-expanded={open} disabled={disabled} onClick={() => setOpen(true)} className={className} style={style}>
        {children}
      </button>
      {open && <Shades anchor={button} value={value} label={label} onChange={onChange} onClose={() => setOpen(false)} />}
    </>
  )
}

function Shades({ anchor, value, label, onChange, onClose }: { anchor: RefObject<HTMLElement | null>; value: string; label: string; onChange: (hex: string) => void; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  usePlaced(anchor, box, { fit: true })
  useDialog(box, onClose)
  // Kept here as well: grey and black have no hue of their own to come back to.
  const [hsv, setHsv] = useState(() => toHsv(value))
  const [code, setCode] = useState(value)
  const [h, s, v] = hsv
  const pick = (next: Hsv) => {
    setHsv(next)
    setCode(toHex(next))
    onChange(toHex(next))
  }
  const point = (e: PointerEvent<HTMLDivElement>) => {
    const r = e.currentTarget.getBoundingClientRect()
    pick([h, unit((e.clientX - r.left) / r.width), 1 - unit((e.clientY - r.top) / r.height)])
  }
  const nudge = (e: KeyboardEvent) => {
    const by = e.shiftKey ? 0.1 : 0.02
    const to: Record<string, Hsv> = { ArrowLeft: [h, unit(s - by), v], ArrowRight: [h, unit(s + by), v], ArrowUp: [h, s, unit(v + by)], ArrowDown: [h, s, unit(v - by)] }
    if (!to[e.key]) return
    e.preventDefault()
    pick(to[e.key])
  }
  return createPortal(
    <div onClick={(e) => e.stopPropagation()} onMouseDown={(e) => e.stopPropagation()}>
      <div aria-hidden className="fixed inset-0 z-50" onClick={onClose} />
      <div ref={box} role="dialog" aria-modal="true" aria-label={label} tabIndex={-1} className={cx(popupBox, 'flex max-w-[246px] flex-col gap-3 p-3')}>
        <div
          role="slider"
          tabIndex={0}
          aria-label={t('color.area')}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(s * 100)}
          aria-valuetext={`${Math.round(s * 100)}%, ${Math.round(v * 100)}%`}
          onKeyDown={nudge}
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId)
            point(e)
          }}
          onPointerMove={(e) => e.currentTarget.hasPointerCapture(e.pointerId) && point(e)}
          className="relative h-[140px] w-full shrink-0 cursor-crosshair touch-none rounded-[4px]"
          style={{ background: `linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, transparent), hsl(${h} 100% 50%)` }}
        >
          <span aria-hidden className="pointer-events-none absolute size-4 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow-[0_0_0_1px_#0008]" style={{ left: `${s * 100}%`, top: `${(1 - v) * 100}%`, background: toHex(hsv) }} />
        </div>
        <Slider aria-label={t('color.hue')} value={h} max={359} track={HUES} onChange={(e) => pick([Number(e.target.value), s, v])} className="w-full" />
        <div className="flex items-center gap-2.5">
          <span aria-hidden className="size-7 shrink-0 rounded-full border border-line-strong" style={{ background: toHex(hsv) }} />
          <Input
            mono
            aria-label={t('color.code')}
            value={code}
            maxLength={7}
            spellCheck={false}
            autoComplete="off"
            onChange={(e) => {
              const text = `#${e.target.value.replace(/[^0-9a-f]/gi, '').slice(0, 6)}`.toLowerCase()
              setCode(text)
              if (text.length !== 7) return
              setHsv(toHsv(text))
              onChange(text)
            }}
            onBlur={() => setCode(toHex(hsv))}
            onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), onClose())}
            className="min-w-0"
          />
        </div>
      </div>
    </div>,
    document.body,
  )
}
