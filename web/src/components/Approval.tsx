import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { api, post, type Approval } from '../api'
import { useOrg } from '../ctx'
import { ago, until } from '../format'
import { known, t, tr } from '../i18n'
import { toolSummary } from '../toolSummary'
import { announce } from './a11y'
import { AgentCharacter } from './Character'
import { isHumanRequest } from './HumanRequest'
import { QuestionForm } from './Question'
import { Button, ErrorText } from './ui'

export function usePendingApprovals() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['approvals', org.id, 'pending'], queryFn: () => api<Approval[]>(`/api/orgs/${org.id}/approvals`), refetchInterval: 10000 })
}

/** Approves or denies a call and says so aloud. */
function useDecide(a: Approval, after?: () => void) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (approve: boolean) => post(`/api/approvals/${a.id}`, { approve }),
    onSuccess: (_, approve) => announce(t(approve ? 'approval.saidYes' : 'approval.saidNo', { agent: a.agent.name })),
    onSettled: async (_, error) => {
      qc.invalidateQueries({ queryKey: ['session', a.session.id] })
      await qc.invalidateQueries({ queryKey: ['approvals'] })
      if (!error) after?.()
    },
  })
}

/** Deny and approve, the same size, so neither is pressed for being bigger. */
export function DecideButtons({ a, wide, after }: { a: Approval; wide?: boolean; after?: () => void }) {
  const decide = useDecide(a, after)
  const buttons = (
    <>
      <Button size={wide ? 'md' : 'sm'} className={wide ? '!h-11' : undefined} disabled={decide.isPending} onClick={() => decide.mutate(false)}>
        {t('approval.deny')}
      </Button>
      <Button size={wide ? 'md' : 'sm'} className={wide ? '!h-11' : undefined} variant="primary" disabled={decide.isPending} onClick={() => decide.mutate(true)}>
        {t('approval.approve')}
      </Button>
    </>
  )
  if (!wide)
    return (
      <span className="flex items-center justify-end gap-2">
        <ErrorText error={decide.error} />
        {buttons}
      </span>
    )
  return (
    <div className="flex flex-col gap-2.5">
      <ErrorText error={decide.error} />
      <div className="grid grid-cols-2 gap-2.5">{buttons}</div>
    </div>
  )
}

export function decisionLabel(a: Approval): string {
  if (a.status === 'approved') return t('approval.approved', { by: a.decided_by ?? '—' })
  if (a.status === 'denied') return t('approval.denied', { by: a.decided_by ?? '—' })
  return t('approval.expired')
}

/** What the agent wants, as the question the person answers. */
function question(a: Approval): string {
  if (isHumanRequest(a)) return tr('human.needs', a.kind ?? '')
  const key = `approval.ask.${a.tool}`
  return known(key) ? t(key) : t('approval.ask', { tool: a.tool.replace(/^mcp__/, '') })
}

const words = (v: unknown): string => (typeof v === 'string' ? v : Array.isArray(v) && v.every((x) => typeof x === 'string') ? v.join(', ') : JSON.stringify(v, null, 1))

/** Who and what come first, the long text last. */
const ORDER = ['to', 'cc', 'bcc', 'subject', 'name', 'path', 'url', 'action']
const rank = (k: string) => (ORDER.includes(k) ? ORDER.indexOf(k) : k === 'body' || k === 'content' ? 99 : 50)

/** Everything a call would do, none of it cut off: people approve only what they can read. */
export function CallPreview({ tool, input }: { tool: string; input: Record<string, unknown> }) {
  const code = tool === 'bash' ? words(input.command ?? '') : tool === 'script' ? words(input.code ?? '') : null
  const box = 'max-h-[260px] overflow-auto rounded-ui border border-line bg-bg'
  if (code !== null)
    return (
      <div role="group" tabIndex={0} aria-label={t('approval.preview')} className={box}>
        <pre className="px-3 py-2.5 font-mono text-[12.5px] leading-relaxed break-words whitespace-pre-wrap">{code}</pre>
      </div>
    )
  const rows = Object.entries(input)
    .filter(([, v]) => v !== null && v !== undefined && v !== '' && !(Array.isArray(v) && !v.length))
    .sort(([a], [b]) => rank(a) - rank(b))
  if (!rows.length) return null
  return (
    <div role="group" tabIndex={0} aria-label={t('approval.preview')} className={box}>
      <dl className="divide-y divide-line font-sans text-[13px]">
        {rows.map(([k, v]) => {
          const text = words(v)
          const label = `approval.field.${k}`
          return (
            <div key={k} className={text.length > 80 || text.includes('\n') ? 'px-3 py-2' : 'flex gap-3 px-3 py-2'}>
              <dt className="shrink-0 text-fg-3">{known(label) ? t(label) : k}</dt>
              <dd className="min-w-0 flex-1 leading-relaxed break-words whitespace-pre-wrap">{text}</dd>
            </div>
          )
        })}
      </dl>
    </div>
  )
}

/** One thing an agent waits for: what it asks, all of what it would do, and the answer. */
export function ApprovalCard({ a, level = 3 }: { a: Approval; level?: 2 | 3 }) {
  const Title = `h${level}` as const
  const human = isHumanRequest(a)
  const reason = human && typeof a.input.reason === 'string' ? a.input.reason : ''
  // The card goes away once decided: the keyboard moves on to the next one, or the page.
  const after = () =>
    setTimeout(() => {
      if (document.activeElement !== document.body) return
      const next = document.querySelector<HTMLElement>('[data-ask]') ?? document.getElementById('main')
      next?.focus()
    }, 50)
  let answer: ReactNode
  if (!a.can_decide) answer = <p className="text-[13px] text-fg-3">{t('approval.waitManager')}</p>
  else if (a.kind === 'question') answer = <QuestionForm a={a} after={after} />
  else if (human)
    // Secrets and the screen are given in the chat, where the card has the form or the screen.
    answer = (
      <Link to={`/chat/${a.session.id}`} className="flex h-11 items-center justify-center rounded-ui bg-ink px-4 text-[14px] font-medium text-on-ink hover:bg-white/85">
        {tr('human.answer', a.kind ?? '')}
      </Link>
    )
  else answer = <DecideButtons a={a} wide after={after} />
  return (
    <article aria-labelledby={`ask-${a.id}`} className="flex min-w-0 flex-col gap-3.5 rounded-card border border-line-strong bg-surface p-4">
      <header className="flex items-start gap-3">
        <AgentCharacter id={a.agent.id} size={40} />
        <div className="min-w-0 flex-1">
          <Title data-ask id={`ask-${a.id}`} tabIndex={-1} className="text-[15px] leading-snug font-semibold">
            {question(a)}
          </Title>
          <p className="mt-0.5 truncate text-[12.5px] text-fg-2">
            {a.agent.name} ·{' '}
            <Link to={`/chat/${a.session.id}`} className="underline decoration-line-strong underline-offset-3 hover:text-fg">
              {a.session.title || t('chat.new')}
            </Link>
          </p>
        </div>
        <time dateTime={a.created_at} className="shrink-0 pt-0.5 font-mono text-[11.5px] text-fg-3">
          {t('time.ago', { t: ago(a.created_at) })}
        </time>
      </header>
      {reason && <p className="text-[14px] leading-relaxed">{reason}</p>}
      {!human && <CallPreview tool={a.tool} input={a.input} />}
      {!human && <p className="font-mono text-[11.5px] leading-relaxed break-words text-fg-3">{t('approval.rule', { rule: a.rule, when: until(a.expires_at) })}</p>}
      {answer}
    </article>
  )
}

/** One line for a list: what the call was about. */
export const callLine = (a: Approval) => toolSummary(a.tool, a.input) || (a.tool === 'script' ? String(a.input.code ?? '') : JSON.stringify(a.input))
