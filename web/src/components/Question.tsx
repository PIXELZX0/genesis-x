import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Check, CircleHelp } from 'lucide-react'
import { useId, useState } from 'react'
import { post, type Approval, type QuestionAnswer } from '../api'
import { until } from '../format'
import { t } from '../i18n'
import { announce } from './a11y'
import { Button, cx, ErrorText, Input, Tag, Tick } from './ui'

interface Asked {
  question: string
  options: { label: string; description?: string | null }[]
  multiple?: boolean | null
}

/** The questions of an ask_user call. */
export const askedQuestions = (input: Record<string, unknown>): Asked[] =>
  Array.isArray(input.questions) ? (input.questions as Asked[]).filter((q) => typeof q?.question === 'string' && Array.isArray(q.options)) : []

/** What someone answered to one question, in a line. */
export const answerLine = (x?: QuestionAnswer) => [...(x?.selected ?? []), x?.text].filter(Boolean).join(', ')

type Draft = { selected: string[]; other: boolean; text: string }
const given = (d: Draft) => d.selected.length > 0 || (d.other && !!d.text.trim())

/** An agent's questions with their options, and room for an answer in one's own words. */
export function QuestionForm({ a, hint, after }: { a: Approval; hint?: string; after?: () => void }) {
  const qc = useQueryClient()
  const asked = askedQuestions(a.input)
  const [drafts, setDrafts] = useState<Draft[]>(() => asked.map(() => ({ selected: [], other: false, text: '' })))
  const settled = async (_: unknown, error: unknown) => {
    qc.invalidateQueries({ queryKey: ['session', a.session.id] })
    await qc.invalidateQueries({ queryKey: ['approvals'] })
    if (!error) after?.()
  }
  const send = useMutation({
    mutationFn: () => post(`/api/approvals/${a.id}/answer`, { answers: drafts.map((d) => ({ selected: d.selected, text: d.other ? d.text.trim() : undefined })) }),
    onSuccess: () => announce(t('human.question.sent', { agent: a.agent.name })),
    onSettled: settled,
  })
  const skip = useMutation({ mutationFn: () => post(`/api/approvals/${a.id}`, { approve: false }), onSettled: settled })
  const pending = send.isPending || skip.isPending
  const ready = drafts.every(given)
  const set = (i: number, d: Partial<Draft>) => setDrafts((all) => all.map((x, k) => (k === i ? { ...x, ...d } : x)))
  return (
    <form
      className="flex flex-col gap-5"
      onSubmit={(e) => {
        e.preventDefault()
        if (ready && !pending) send.mutate()
      }}
    >
      {asked.map((q, i) => (
        <Choices key={i} q={q} d={drafts[i]} set={(d) => set(i, d)} />
      ))}
      <div className="flex flex-wrap items-center justify-end gap-2">
        <span className="min-w-[12rem] flex-1 text-[12px] text-fg-3 max-md:basis-full">{[hint, t('human.question.until', { when: until(a.expires_at) })].filter(Boolean).join(' · ')}</span>
        <ErrorText error={send.error ?? skip.error} />
        <Button size="sm" disabled={pending} onClick={() => skip.mutate()}>
          {t('human.question.skip')}
        </Button>
        <Button size="sm" variant="primary" type="submit" disabled={!ready || pending} data-testid="answer-question">
          {t('human.question.send')}
        </Button>
      </div>
    </form>
  )
}

function Choices({ q, d, set }: { q: Asked; d: Draft; set: (d: Partial<Draft>) => void }) {
  const name = useId()
  const many = !!q.multiple
  const pick = (label: string) =>
    many ? set({ selected: d.selected.includes(label) ? d.selected.filter((x) => x !== label) : [...d.selected, label] }) : set({ selected: [label], other: false })
  const row = (key: string, checked: boolean, onChange: () => void, title: string, sub?: string | null) => (
    <label
      key={key}
      className={cx(
        'relative flex cursor-pointer items-start gap-3 rounded-ui border px-3 py-2.5 has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ink',
        checked ? 'border-ink' : 'border-line-strong hover:border-fg-3',
      )}
    >
      <input type={many ? 'checkbox' : 'radio'} name={name} checked={checked} onChange={onChange} className="sr-only" />
      <span className="flex h-[21px] items-center">{many ? <Tick checked={checked} /> : <Radio checked={checked} />}</span>
      <span className="min-w-0 flex-1">
        <span className="block text-[14px] leading-[21px] break-words">{title}</span>
        {sub && <span className="block text-[12.5px] leading-relaxed break-words text-fg-2">{sub}</span>}
      </span>
    </label>
  )
  return (
    <fieldset className="flex min-w-0 flex-col gap-2">
      <legend className="mb-2 text-[14.5px] leading-relaxed font-medium break-words whitespace-pre-wrap">
        {q.question}
        {many && <span className="ml-2 text-[12.5px] font-normal text-fg-3">{t('human.question.many')}</span>}
      </legend>
      {q.options.map((o) => row(o.label, d.selected.includes(o.label), () => pick(o.label), o.label, o.description))}
      {row('', d.other, () => set(many ? { other: !d.other } : { other: true, selected: [] }), t('human.question.other'))}
      {d.other && <Input autoFocus value={d.text} maxLength={2000} onChange={(e) => set({ text: e.target.value })} aria-label={t('human.question.other')} placeholder={t('human.question.otherHint')} />}
    </fieldset>
  )
}

const Radio = ({ checked }: { checked: boolean }) => (
  <span aria-hidden className={cx('flex size-[18px] shrink-0 items-center justify-center rounded-full border', checked ? 'border-ink' : 'border-field')}>
    {checked && <span className="size-[9px] rounded-full bg-ink" />}
  </span>
)

/** The line that says how questions ended, when no option was picked. */
export function questionOutcome(a: Approval): string {
  const by = a.decided_by ?? '—'
  if (a.status === 'expired') return t('human.expired')
  if (a.status === 'denied') return t('human.question.skipped', { by })
  return a.result?.message ? t('human.question.byMessage', { by }) : t('human.question.answered', { by })
}

/** An ask_user call in the chat: the form while it waits, then the questions with their answers. */
export function QuestionCard({ input, a }: { input: Record<string, unknown>; a?: Approval }) {
  const waiting = a?.status === 'pending'
  const answers = a?.result?.answers
  return (
    <section aria-label={t('human.kind.question')} className={cx('overflow-hidden rounded-ui border', waiting ? 'border-warn/70' : 'border-line-strong')}>
      <header className="flex min-h-[38px] items-center gap-2.5 bg-surface/60 px-3 py-1.5">
        <CircleHelp size={15} aria-hidden className="shrink-0 text-fg-2" />
        <span className="min-w-0 flex-1 truncate text-[13px] text-fg-2">{a && !waiting ? questionOutcome(a) : t('human.kind.question')}</span>
        {waiting && <Tag tone="warn" className="h-[20px]">{t('human.needs.question')}</Tag>}
      </header>
      <div className="border-t border-line px-3 py-3">
        {a && waiting && a.can_decide ? (
          <QuestionForm key={a.id} a={a} hint={t('human.question.orWrite')} />
        ) : (
          <dl className="flex flex-col gap-3">
            {askedQuestions(input).map((q, i) => (
              <div key={i}>
                <dt className="text-[13px] leading-relaxed break-words whitespace-pre-wrap text-fg-2">{q.question}</dt>
                {answers?.[i] && (
                  <dd className="mt-0.5 flex items-start gap-2 text-[14px] leading-relaxed">
                    <Check size={14} aria-hidden className="mt-1 shrink-0 text-ok" />
                    <span className="min-w-0 break-words whitespace-pre-wrap">{answerLine(answers[i])}</span>
                  </dd>
                )}
              </div>
            ))}
          </dl>
        )}
      </div>
    </section>
  )
}
