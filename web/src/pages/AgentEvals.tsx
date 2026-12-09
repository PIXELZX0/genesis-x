import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUpRight, Check, Ellipsis, LoaderCircle, Minus, Play, Plus, Trash2, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { api, del, post, put, type Agent } from '../api'
import { Button, ErrorText, Field, Input, Modal, Panel, Segmented, Select, Textarea, cx } from '../components/ui'
import { ago, clock, compact, duration } from '../format'
import { t } from '../i18n'

type CheckType = 'contains' | 'not_contains' | 'regex' | 'tool' | 'not_tool' | 'judge'
interface CheckDef {
  type: CheckType
  value: string
}
interface CaseDef {
  name: string
  prompt: string
  checks: CheckDef[]
}
interface RunSummary {
  id: string
  status: 'running' | 'done' | 'cancelled'
  model: string
  passed: number
  total: number
  started_at: string
  finished_at: string | null
}
interface Suite {
  id: string
  name: string
  cases: CaseDef[]
  updated_at: string
  last_run: RunSummary | null
}
interface Result {
  idx: number
  name: string
  session_id: string | null
  status: 'pending' | 'running' | 'pass' | 'fail' | 'error' | 'cancelled'
  checks: { type: CheckType; value: string; pass: boolean; detail: string }[]
  error: string | null
  tokens: number | null
  duration_ms: number | null
}
interface RunDetail extends RunSummary {
  suite: { id: string; name: string }
  results: Result[]
}

const TYPES: CheckType[] = ['contains', 'not_contains', 'regex', 'tool', 'not_tool', 'judge']
const checkLabel = (c: { type: CheckType; value: string }) => t(`evals.check.${c.type}` as 'evals.check.contains', { value: c.value })

function Score({ passed, total }: { passed: number; total: number }) {
  const p = total ? passed / total : 0
  return (
    <span className="flex items-center gap-2">
      <span className="h-1 w-[90px] overflow-hidden rounded-full bg-line-strong">
        <span className={cx('block h-full rounded-full', p === 1 ? 'bg-ok' : p === 0 ? 'bg-err' : 'bg-warn')} style={{ width: `${Math.round(p * 100)}%` }} />
      </span>
      <span className="font-mono text-[11.5px] text-fg-2">
        {passed} / {total}
      </span>
    </span>
  )
}

/** The Evals tab: suites of prompts with checks, their runs and results. */
export function EvalsTab({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const suites = useQuery({
    queryKey: ['evals', agent.id],
    queryFn: () => api<Suite[]>(`/api/agents/${agent.id}/evals`),
    refetchInterval: (q) => (q.state.data?.some((s) => s.last_run?.status === 'running') ? 2000 : 15000),
  })
  const [selected, setSelected] = useState<string | null>(null)
  const [editing, setEditing] = useState<Suite | 'new' | CaseDef[] | null>(null)
  const list = suites.data ?? []
  const current = list.find((s) => s.id === selected) ?? list.find((s) => s.last_run) ?? list[0]
  const start = useMutation({
    mutationFn: (s: Suite) => post<{ id: string }>(`/api/evals/${s.id}/runs`),
    onSuccess: (_, s) => setSelected(s.id),
    onSettled: () => {
      qc.invalidateQueries({ queryKey: ['evals', agent.id] })
      qc.invalidateQueries({ queryKey: ['eval-runs'] })
    },
  })
  const importJson = () => {
    const text = prompt(t('evals.importPrompt'))
    if (!text) return
    try {
      const v = JSON.parse(text)
      setEditing(Array.isArray(v) ? v : v.cases ? { id: '', name: v.name ?? '', cases: v.cases, updated_at: '', last_run: null } : 'new')
    } catch {
      alert(t('evals.importBad'))
    }
  }
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
      <div className="flex flex-col gap-6">
        <Panel title={t('evals.suites')}>
          {list.map((s) => (
            <div key={s.id} onClick={() => setSelected(s.id)} className={cx('flex cursor-pointer items-center gap-3 border-b border-line px-4 py-3', current?.id === s.id && 'bg-surface/60')}>
              <div className="min-w-0 flex-1">
                <p className="truncate font-mono text-[13px]">{s.name}</p>
                <p className="truncate text-[12px] text-fg-3">
                  {s.cases.length === 1 ? t('evals.oneCase') : t('evals.cases', { n: s.cases.length })}
                  {' · '}
                  {s.last_run ? (s.last_run.status === 'running' ? t('evals.runningNow') : t('evals.lastRun', { when: ago(s.last_run.started_at) })) : t('evals.neverRun')}
                </p>
              </div>
              {s.last_run && <Score passed={s.last_run.passed} total={s.last_run.total} />}
              <span className="flex w-[80px] justify-end" onClick={(e) => e.stopPropagation()}>
                {s.last_run?.status === 'running' ? (
                  <span className="flex items-center gap-1.5 font-mono text-[11px] text-run">
                    <LoaderCircle size={13} className="animate-spin" /> {t('evals.running')}
                  </span>
                ) : (
                  <Button size="sm" icon={<Play size={12} />} disabled={start.isPending} onClick={() => start.mutate(s)}>
                    {t('evals.run')}
                  </Button>
                )}
              </span>
              <span onClick={(e) => e.stopPropagation()}>
                <SuiteMenu agent={agent} suite={s} onEdit={() => setEditing(s)} />
              </span>
            </div>
          ))}
          <div className="flex items-center justify-between px-4 py-2.5">
            <button type="button" onClick={() => setEditing('new')} className="flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
              <Plus size={14} /> {t('evals.new')}
            </button>
            <button type="button" onClick={importJson} className="cursor-pointer font-mono text-[11px] text-fg-3 hover:text-fg-2">
              {t('evals.import')}
            </button>
          </div>
          {list.length === 0 && <p className="border-t border-line px-4 py-2.5 text-[12.5px] leading-relaxed text-fg-3">{t('evals.empty')}</p>}
        </Panel>
        {start.error && <ErrorText error={start.error} />}
        {current?.last_run && <RunPanel suite={current} />}
      </div>
      <div className="flex flex-col gap-6">
        {current?.last_run && <History suite={current} />}
        <Panel title={t('evals.how')} bodyClass="flex flex-col gap-3 px-4 py-4 text-[12.5px] leading-relaxed text-fg-2">
          <p>{t('evals.how1')}</p>
          <p className="font-mono text-[11.5px] text-fg-3">{TYPES.map((x) => t(`evals.type.${x}` as 'evals.type.contains')).join(' · ')}</p>
          <p>{t('evals.how2')}</p>
        </Panel>
      </div>
      {editing && <SuiteModal agent={agent} suite={editing === 'new' ? null : Array.isArray(editing) ? { id: '', name: '', cases: editing, updated_at: '', last_run: null } : editing} onClose={() => setEditing(null)} />}
    </div>
  )
}

function RunPanel({ suite }: { suite: Suite }) {
  const qc = useQueryClient()
  const id = suite.last_run!.id
  const run = useQuery({
    queryKey: ['eval-run', id],
    queryFn: () => api<RunDetail>(`/api/eval-runs/${id}`),
    refetchInterval: (q) => (q.state.data?.status === 'running' ? 1500 : false),
  })
  const cancel = useMutation({ mutationFn: () => post(`/api/eval-runs/${id}/cancel`), onSettled: () => qc.invalidateQueries({ queryKey: ['evals'] }) })
  const r = run.data
  return (
    <Panel
      title={`${t('evals.runOf', { name: suite.name })} · ${ago(suite.last_run!.started_at)} · ${suite.last_run!.model}`}
      action={
        r?.status === 'running' && (
          <button type="button" className="cursor-pointer font-mono text-[11px] text-fg-3 hover:text-fg" onClick={() => cancel.mutate()}>
            {t('evals.cancel')}
          </button>
        )
      }
    >
      {r?.results.map((x) => (
        <div key={x.idx} className="flex items-center gap-3 border-b border-line px-4 py-3 last:border-b-0">
          <span className="shrink-0">
            {x.status === 'pass' ? <Check size={14} className="text-ok" /> : x.status === 'fail' || x.status === 'error' ? <X size={14} className="text-err" /> : x.status === 'running' ? <LoaderCircle size={14} className="animate-spin text-run" /> : <Minus size={14} className="text-fg-3" />}
          </span>
          <div className="min-w-0 flex-1">
            <p className="truncate font-mono text-[12.5px]">{x.name}</p>
            <p className={cx('truncate text-[12px]', x.status === 'fail' || x.status === 'error' ? 'text-err' : 'text-fg-3')} title={x.error ?? undefined}>
              {x.error ??
                (x.checks.length
                  ? (x.status === 'fail' ? x.checks.filter((c) => !c.pass) : x.checks).map((c) => `${checkLabel(c)}${c.type === 'judge' || !c.pass ? `: ${c.detail}` : ''}`).join(' · ')
                  : x.status === 'pending'
                    ? t('evals.waiting')
                    : x.status === 'running'
                      ? t('evals.running')
                      : t('evals.noChecks'))}
            </p>
          </div>
          <span className="w-[60px] text-right font-mono text-[11.5px] text-fg-2">{x.tokens != null ? compact(x.tokens) : ''}</span>
          <span className="w-[60px] text-right font-mono text-[11.5px] text-fg-2">{x.duration_ms != null ? duration(x.duration_ms) : ''}</span>
          {x.session_id ? (
            <Link to={`/chat/${x.session_id}`} title={t('evals.openSession')} className="text-fg-3 hover:text-fg">
              <ArrowUpRight size={13} />
            </Link>
          ) : (
            <span className="w-[13px]" />
          )}
        </div>
      ))}
    </Panel>
  )
}

function History({ suite }: { suite: Suite }) {
  const runs = useQuery({ queryKey: ['eval-runs', suite.id, suite.last_run?.id, suite.last_run?.status], queryFn: () => api<RunSummary[]>(`/api/evals/${suite.id}/runs`) })
  return (
    <Panel title={t('evals.history', { name: suite.name })}>
      {runs.data?.slice(0, 8).map((r) => (
        <div key={r.id} className="flex items-center gap-3 border-b border-line px-4 py-2.5 last:border-b-0">
          <div className="min-w-0 flex-1">
            <p className="text-[12.5px]">{clock(r.started_at)}</p>
            <p className="truncate font-mono text-[11px] text-fg-3">
              {r.model}
              {r.status !== 'done' && ` · ${t(`evals.status.${r.status}` as 'evals.status.running')}`}
            </p>
          </div>
          <Score passed={r.passed} total={r.total} />
        </div>
      ))}
    </Panel>
  )
}

function SuiteMenu({ agent, suite, onEdit }: { agent: Agent; suite: Suite; onEdit: () => void }) {
  const qc = useQueryClient()
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const h = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false)
    window.addEventListener('mousedown', h)
    return () => window.removeEventListener('mousedown', h)
  }, [open])
  const remove = useMutation({ mutationFn: () => del(`/api/evals/${suite.id}`), onSettled: () => qc.invalidateQueries({ queryKey: ['evals', agent.id] }) })
  const item = 'block w-full cursor-pointer px-3 py-1.5 text-left text-[13px] hover:bg-line/50'
  return (
    <div ref={ref} className="relative">
      <button type="button" onClick={() => setOpen(!open)} className="cursor-pointer text-fg-3 hover:text-fg">
        <Ellipsis size={16} />
      </button>
      {open && (
        <div className="absolute top-6 right-0 z-20 w-[170px] rounded-ui border border-line-strong bg-surface py-1 shadow-xl">
          <button type="button" className={item} onClick={() => (setOpen(false), onEdit())}>
            {t('common.edit')}
          </button>
          <button type="button" className={item} onClick={() => (setOpen(false), navigator.clipboard?.writeText(JSON.stringify({ name: suite.name, cases: suite.cases }, null, 2)))}>
            {t('evals.copyJson')}
          </button>
          <button type="button" className={cx(item, 'text-err')} onClick={() => (setOpen(false), confirm(t('evals.deleteConfirm', { name: suite.name })) && remove.mutate())}>
            {t('common.delete')}
          </button>
        </div>
      )}
    </div>
  )
}

const blankCase = (n: number): CaseDef => ({ name: `case-${n}`, prompt: '', checks: [{ type: 'contains', value: '' }] })

function SuiteModal({ agent, suite, onClose }: { agent: Agent; suite: Suite | null; onClose: () => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState(suite?.name ?? '')
  const [cases, setCases] = useState<CaseDef[]>(suite?.cases.length ? suite.cases : [blankCase(1)])
  const setCase = (i: number, c: Partial<CaseDef>) => setCases(cases.map((x, k) => (k === i ? { ...x, ...c } : x)))
  const save = useMutation({
    mutationFn: () => {
      const body = { name: name.trim(), cases: cases.map((c) => ({ ...c, checks: c.checks.filter((ch) => ch.value.trim()) })) }
      return suite?.id ? put(`/api/evals/${suite.id}`, body) : post(`/api/agents/${agent.id}/evals`, body)
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['evals', agent.id] })
      onClose()
    },
  })
  return (
    <Modal
      title={suite?.id ? t('evals.edit') : t('evals.new')}
      subtitle={t('evals.editSub')}
      onClose={onClose}
      width={640}
      footer={
        <>
          <ErrorText error={save.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || save.isPending} onClick={() => save.mutate()}>
            {t('evals.save')}
          </Button>
        </>
      }
    >
      <Field label={t('col.name')}>
        <Input mono autoFocus value={name} placeholder="release-checks" onChange={(e) => setName(e.target.value)} />
      </Field>
      {cases.map((c, i) => (
        <div key={i} className="flex flex-col gap-3 rounded-ui border border-line p-3">
          <div className="flex items-center gap-2">
            <span className="w-4 font-mono text-[11px] text-fg-3">{i + 1}</span>
            <Input mono value={c.name} onChange={(e) => setCase(i, { name: e.target.value })} />
            <button type="button" title={t('common.delete')} disabled={cases.length === 1} className="cursor-pointer text-fg-3 hover:text-fg disabled:opacity-30" onClick={() => setCases(cases.filter((_, k) => k !== i))}>
              <Trash2 size={15} />
            </button>
          </div>
          <Textarea value={c.prompt} placeholder={t('evals.promptPh')} className="min-h-[64px]" onChange={(e) => setCase(i, { prompt: e.target.value })} />
          {c.checks.map((ch, j) => (
            <div key={j} className="flex items-center gap-2">
              <Select className="w-[170px]" value={ch.type} onChange={(e) => setCase(i, { checks: c.checks.map((x, k) => (k === j ? { ...x, type: e.target.value as CheckType } : x)) })}>
                {TYPES.map((x) => (
                  <option key={x} value={x}>
                    {t(`evals.type.${x}` as 'evals.type.contains')}
                  </option>
                ))}
              </Select>
              <Input mono value={ch.value} placeholder={t(`evals.ph.${ch.type}` as 'evals.ph.contains')} onChange={(e) => setCase(i, { checks: c.checks.map((x, k) => (k === j ? { ...x, value: e.target.value } : x)) })} />
              <button type="button" className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => setCase(i, { checks: c.checks.filter((_, k) => k !== j) })}>
                <X size={15} />
              </button>
            </div>
          ))}
          <button type="button" className="flex cursor-pointer items-center gap-1.5 self-start text-[12.5px] text-fg-2 hover:text-fg" onClick={() => setCase(i, { checks: [...c.checks, { type: 'contains', value: '' }] })}>
            <Plus size={13} /> {t('evals.addCheck')}
          </button>
        </div>
      ))}
      <button type="button" className="flex cursor-pointer items-center gap-1.5 self-start text-[13px] hover:text-fg" onClick={() => setCases([...cases, blankCase(cases.length + 1)])}>
        <Plus size={14} /> {t('evals.addCase')}
      </button>
    </Modal>
  )
}

/** Download an agent's sessions as JSON Lines. */
export function ExportModal({ agentId, agentName, onClose }: { agentId: string; agentName: string; onClose: () => void }) {
  const [format, setFormat] = useState<'openai' | 'native'>('openai')
  const [okOnly, setOkOnly] = useState<'all' | 'ok'>('ok')
  const [days, setDays] = useState<'7' | '30' | 'all'>('30')
  const params = new URLSearchParams({ format, ok_only: String(okOnly === 'ok'), ...(days === 'all' ? {} : { days }) })
  return (
    <Modal
      title={t('export.title')}
      subtitle={t('export.sub', { name: agentName })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <a href={`/api/agents/${agentId}/export?${params}`} download onClick={() => setTimeout(onClose, 300)} className="inline-flex h-[34px] items-center rounded-ui bg-ink px-4 text-[14px] font-medium text-on-ink hover:bg-white/85">
            {t('export.download')}
          </a>
        </>
      }
    >
      <Field label={t('export.format')} hint={t('export.formatHint')}>
        <Segmented value={format} onChange={setFormat} options={[{ id: 'native', label: 'Genesis X' }, { id: 'openai', label: t('export.openai') }]} className="self-start" />
      </Field>
      <Field label={t('export.sessions')}>
        <Segmented value={okOnly} onChange={setOkOnly} options={[{ id: 'all', label: t('export.all') }, { id: 'ok', label: t('export.ok') }]} className="self-start" />
      </Field>
      <Field label={t('export.period')}>
        <Segmented value={days} onChange={setDays} options={[{ id: '7', label: t('export.days', { n: 7 }) }, { id: '30', label: t('export.days', { n: 30 }) }, { id: 'all', label: t('export.all') }]} className="self-start" />
      </Field>
      <p className="text-[12.5px] text-fg-3">{t('export.note')}</p>
    </Modal>
  )
}
