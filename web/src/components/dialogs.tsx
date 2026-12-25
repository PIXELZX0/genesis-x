/**
 * The panel's own warnings and questions, in place of the browser's `confirm`, `prompt` and `alert`.
 * Any handler can ask and wait for the answer; `Dialogs`, once in the app, shows what is asked.
 */
import { CircleAlert, TriangleAlert } from 'lucide-react'
import { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react'
import { useLocation } from 'react-router-dom'
import { t } from '../i18n'
import { TOUCH } from './a11y'
import { Button, ErrorText, Field, Input, Modal, Sheet, Textarea, cx } from './ui'

interface Question {
  title: string
  body?: string
  /** What the button that agrees says: what will happen, not "OK". */
  action: string
  tone: 'danger' | 'plain'
  /** Nothing to refuse, only to read. */
  notice?: boolean
}

interface TextQuestion {
  title: string
  /** Names the field. */
  label: string
  action: string
  value?: string
  /** An empty answer counts too. */
  optional?: boolean
  /** A large field, for text pasted in. */
  long?: boolean
  /** Says what is wrong with an answer; the dialog stays open until nothing is. */
  check?: (text: string) => string | null
}

type Asked = { id: number; answer: (text: string | null) => void } & ({ kind: 'yesno'; q: Question } | { kind: 'text'; q: TextQuestion })

/** What waits for an answer; the first is on screen. */
let asked: Asked[] = []
let count = 0
const watching = new Set<() => void>()
const set = (next: Asked[]) => {
  asked = next
  watching.forEach((f) => f())
}
const watch = (f: () => void) => {
  watching.add(f)
  return () => void watching.delete(f)
}

function ask(x: { kind: 'yesno'; q: Question } | { kind: 'text'; q: TextQuestion }) {
  return new Promise<string | null>((resolve) => {
    const id = ++count
    const answer = (text: string | null) => {
      set(asked.filter((a) => a.id !== id))
      resolve(text)
    }
    set([...asked, { ...x, id, answer }])
  })
}

/** "Delete it? Its disk is destroyed.": the question is the title, and what comes of it goes under. */
function split(text: string): { title: string; body?: string } {
  const m = /^(.+?\?)\s+(.+)$/s.exec(text)
  return m ? { title: m[1], body: m[2] } : { title: text }
}

/** Asks before something happens. `action` names it on the button; `danger` is for what cannot be taken back. */
export const askConfirm = async (question: string, action: string, tone: 'danger' | 'plain' = 'danger') => (await ask({ kind: 'yesno', q: { ...split(question), action, tone } })) !== null

/** Asks for a line of text, or `long` text. Null when they changed their mind. */
export const askText = (q: TextQuestion) => ask({ kind: 'text', q })

/** Says that something went wrong, where the page has no place for it. */
export const showError = async (e: unknown) => {
  await ask({ kind: 'yesno', q: { title: t('dialog.failed'), body: e instanceof Error ? e.message : String(e), action: t('common.ok'), tone: 'danger', notice: true } })
}

/** Shows what `askConfirm`, `askText` and `showError` ask, one at a time. */
export function Dialogs() {
  const now = useSyncExternalStore(watch, () => asked[0])
  // A question belongs to the page that asked it.
  const { pathname } = useLocation()
  const on = useRef(pathname)
  useEffect(() => {
    if (on.current === pathname) return
    on.current = pathname
    asked.forEach((a) => a.answer(null))
  }, [pathname])
  if (!now) return null
  return now.kind === 'text' ? <AskText key={now.id} q={now.q} answer={now.answer} /> : <AskConfirm key={now.id} q={now.q} answer={now.answer} />
}

function AskConfirm({ q, answer }: { q: Question; answer: Asked['answer'] }) {
  const id = useId()
  const danger = q.tone === 'danger'
  const Icon = q.notice ? CircleAlert : TriangleAlert
  return (
    <Sheet role="alertdialog" labelledBy={`${id}t`} describedBy={q.body ? `${id}b` : undefined} width={420} onClose={() => answer(null)}>
      <div data-testid="ask" className="flex items-start gap-3.5 overflow-y-auto overscroll-contain px-5 pt-5 pb-5 md:px-6 md:pt-6">
        <span aria-hidden className={cx('flex size-9 shrink-0 items-center justify-center rounded-full border', danger ? 'border-err/40 bg-err/10 text-err' : 'border-warn/40 bg-warn/10 text-warn')}>
          <Icon size={17} />
        </span>
        <div className={cx('min-w-0 [overflow-wrap:anywhere] [word-break:keep-all]', q.body ? 'pt-0.5' : 'self-center')}>
          <h2 id={`${id}t`} className="text-[15.5px] leading-snug font-semibold">
            {q.title}
          </h2>
          {q.body && (
            <p id={`${id}b`} className="mt-1.5 text-[13.5px] leading-relaxed whitespace-pre-line text-fg-2">
              {q.body}
            </p>
          )}
        </div>
      </div>
      <div className="flex justify-end gap-2 border-t border-line px-5 pt-4 pb-[max(1rem,env(safe-area-inset-bottom))] max-md:*:flex-1 md:px-6">
        {/* Enter must not do what cannot be taken back. */}
        {!q.notice && (
          <Button autoFocus={danger} onClick={() => answer(null)}>
            {t('common.cancel')}
          </Button>
        )}
        <Button variant={danger && !q.notice ? 'danger' : 'primary'} autoFocus={!danger || q.notice} onClick={() => answer('')} data-testid="ask-yes">
          {q.action}
        </Button>
      </div>
    </Sheet>
  )
}

function AskText({ q, answer }: { q: TextQuestion; answer: Asked['answer'] }) {
  const form = useId()
  const [text, setText] = useState(q.value ?? '')
  const [wrong, setWrong] = useState<string | null>(null)
  const p = {
    value: text,
    onChange: (e: { target: { value: string } }) => {
      setText(e.target.value)
      setWrong(null)
    },
    autoFocus: true,
    // The name there is, ready to be typed over; a finger would get the copy menu instead.
    onFocus: (e: { target: { select: () => void } }) => !matchMedia(TOUCH).matches && e.target.select(),
  }
  return (
    <Modal
      title={q.title}
      width={q.long ? 560 : 420}
      onClose={() => answer(null)}
      footer={
        <>
          <Button onClick={() => answer(null)}>{t('common.cancel')}</Button>
          <Button variant="primary" type="submit" form={form} disabled={!q.optional && !text.trim()}>
            {q.action}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          if (!q.optional && !text.trim()) return
          const problem = q.check?.(text) ?? null
          if (problem) setWrong(problem)
          else answer(text)
        }}
      >
        <Field label={q.label}>{q.long ? <Textarea {...p} spellCheck={false} className="min-h-[180px] font-mono text-[13px]" /> : <Input {...p} />}</Field>
        <ErrorText error={wrong} />
      </form>
    </Modal>
  )
}
