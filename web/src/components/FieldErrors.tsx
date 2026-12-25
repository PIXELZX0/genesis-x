/** What is wrong with a form's field, in the panel's words and style instead of the browser's own bubble. */
import { CircleAlert } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { t } from '../i18n'
import { popupBox, usePlaced } from './popup'
import { cx } from './ui'

type Checked = HTMLInputElement | HTMLTextAreaElement

function problem(el: Checked) {
  if (el.validity.valueMissing) return t('valid.required')
  if (el.validity.typeMismatch && el.type === 'email') return t('valid.email')
  return el.validationMessage
}

/** Once in the app: shows the first field a form was refused for, until it is changed or left. */
export function FieldErrors() {
  const [bad, setBad] = useState<{ el: Checked; text: string; at: number } | null>(null)
  useEffect(() => {
    // The browser tells of every wrong field in turn, all at once; people get to them one by one.
    let told = false
    const invalid = (e: Event) => {
      if (!(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) return
      e.preventDefault()
      if (told) return
      told = true
      setTimeout(() => (told = false))
      e.target.focus()
      setBad({ el: e.target, text: problem(e.target), at: e.timeStamp })
    }
    document.addEventListener('invalid', invalid, true)
    return () => document.removeEventListener('invalid', invalid, true)
  }, [])
  useEffect(() => {
    if (!bad) return
    const { el } = bad
    const clear = () => setBad(null)
    el.setAttribute('aria-invalid', 'true')
    el.addEventListener('input', clear)
    el.addEventListener('blur', clear)
    return () => {
      el.removeAttribute('aria-invalid')
      el.removeEventListener('input', clear)
      el.removeEventListener('blur', clear)
    }
  }, [bad])
  return bad && <Bubble key={bad.at} el={bad.el} text={bad.text} />
}

function Bubble({ el, text }: { el: Checked; text: string }) {
  const anchor = useRef<HTMLElement>(el)
  const box = useRef<HTMLDivElement>(null)
  usePlaced(anchor, box, { fit: true })
  return createPortal(
    <div ref={box} role="alert" className={cx(popupBox, 'flex max-w-[360px] items-start gap-2 !border-err/50 px-3 py-2 text-[13px] leading-snug')}>
      <CircleAlert size={15} aria-hidden className="mt-px shrink-0 text-err" />
      <span className="[word-break:keep-all]">{text}</span>
    </div>,
    document.body,
  )
}
