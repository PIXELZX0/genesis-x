import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { X } from 'lucide-react'
import { Link } from 'react-router-dom'
import { api, patch, post, type Agent } from '../api'
import { Button, ErrorText, Panel, Segmented, Tag } from '../components/ui'
import { ago } from '../format'
import { t } from '../i18n'

type Mode = 'off' | 'suggest' | 'auto'

interface Suggestion {
  id: string
  kind: 'long_term_append' | 'long_term_edit' | 'memo_write'
  change: { text?: string; old?: string; new?: string; name?: string; description?: string; content?: string }
  reason: string
  status: 'pending' | 'applied' | 'rejected' | 'failed'
  error: string | null
  session: { id: string; title: string | null } | null
  created_at: string
  decided_at: string | null
}

/** The review setting and what reviews proposed, on the agent's Memory tab. */
export function MemoryReviewPanels({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const mode: Mode = agent.harness.memory_review ?? 'off'
  const list = useQuery({ queryKey: ['memory-suggestions', agent.id], queryFn: () => api<Suggestion[]>(`/api/agents/${agent.id}/memory-suggestions`), refetchInterval: 30000 })
  const setMode = useMutation({
    mutationFn: (m: Mode) => patch(`/api/agents/${agent.id}`, { harness: { ...agent.harness, memory_review: m === 'off' ? undefined : m } }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['agent', agent.id] }),
  })
  const decide = useMutation({
    mutationFn: ({ s, apply }: { s: Suggestion; apply: boolean }) => post(`/api/agents/${agent.id}/memory-suggestions/${s.id}`, { apply }),
    onSettled: () => {
      qc.invalidateQueries({ queryKey: ['memory-suggestions', agent.id] })
      qc.invalidateQueries({ queryKey: ['memories', agent.id] })
      qc.invalidateQueries({ queryKey: ['long-term-memory', agent.id] })
    },
  })
  const all = list.data ?? []
  const open = all.filter((s) => s.status === 'pending' || s.status === 'failed')
  const recent = all.filter((s) => s.status === 'applied').slice(0, 5)
  return (
    <>
      <Panel title={t('review.title')}>
        <div className="flex items-center justify-between gap-6 px-4 py-3">
          <div>
            <p className="text-[14px]">{t('review.setting')}</p>
            <p className="text-[12.5px] text-fg-3">{t('review.settingSub')}</p>
          </div>
          <Segmented
            value={mode}
            onChange={(m) => setMode.mutate(m)}
            options={[
              { id: 'off', label: t('review.off') },
              { id: 'suggest', label: t('review.suggest') },
              { id: 'auto', label: t('review.auto') },
            ]}
          />
        </div>
        {setMode.error && <div className="px-4 pb-3"><ErrorText error={setMode.error} /></div>}
      </Panel>
      {open.length > 0 && (
        <Panel title={`${t('review.suggested')} · ${open.length}`}>
          {open.map((s) => (
            <Row key={s.id} s={s}>
              <Button size="sm" disabled={decide.isPending} onClick={() => decide.mutate({ s, apply: true })}>
                {s.status === 'failed' ? t('review.retry') : t('review.apply')}
              </Button>
              <button type="button" title={t('review.reject')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => decide.mutate({ s, apply: false })}>
                <X size={15} />
              </button>
            </Row>
          ))}
          {decide.error && <div className="px-4 py-3"><ErrorText error={decide.error} /></div>}
        </Panel>
      )}
      {recent.length > 0 && (
        <Panel title={t('review.saved')}>
          {recent.map((s) => (
            <Row key={s.id} s={s} />
          ))}
        </Panel>
      )}
    </>
  )
}

function Row({ s, children }: { s: Suggestion; children?: React.ReactNode }) {
  const c = s.change
  const [tag, title, body] =
    s.kind === 'memo_write'
      ? ['memo', c.name ?? '', c.content ?? '']
      : s.kind === 'long_term_append'
        ? ['long-term', t('review.addLine'), c.text ?? '']
        : ['long-term', t('review.changeLine'), `${c.old} → ${c.new || t('review.removed')}`]
  return (
    <div className="flex items-start gap-3 border-b border-line px-4 py-3 last:border-b-0">
      <span className="w-[84px] shrink-0 pt-0.5">
        <Tag>{tag}</Tag>
      </span>
      <div className="min-w-0 flex-1">
        <p className={s.kind === 'memo_write' ? 'font-mono text-[13px]' : 'text-[13px]'}>
          {title}
          {s.kind === 'memo_write' && c.description && <span className="ml-2 font-sans text-[12.5px] text-fg-3">{c.description}</span>}
        </p>
        <p className="mt-0.5 line-clamp-3 text-[12.5px] leading-relaxed whitespace-pre-wrap text-fg-2">{body}</p>
        <p className="mt-0.5 text-[11.5px] text-fg-3">
          {s.session ? (
            <Link to={`/chat/${s.session.id}`} className="hover:text-fg">
              {t('review.from', { title: s.session.title || t('chat.new') })}
            </Link>
          ) : (
            t('review.fromDeleted')
          )}
          {' · '}
          {ago(s.decided_at ?? s.created_at)}
          {s.reason && ` · ${s.reason}`}
        </p>
        {s.error && <p className="mt-1 font-mono text-[11.5px] text-err">{s.error}</p>}
      </div>
      {children}
    </div>
  )
}
