import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowUpRight, Bot, Check, Download, FileUp, GraduationCap, Plus, Trash2, User } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router-dom'
import { api, del, patch, post, type Skill, type SkillDetail } from '../api'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Button, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Status, Tabs, Tag, Td, Textarea, Th, Table, RowLink } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, dateTime } from '../format'
import { t } from '../i18n'

/** Skills nobody loaded for this long show under Unused. */
const STALE_DAYS = 30

export function useSkills() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['skills', org.id], queryFn: () => api<{ skills: Skill[]; can_create: boolean }>(`/api/orgs/${org.id}/skills`) })
}

function stale(s: Skill) {
  const last = new Date(s.last_used_at ?? s.created_at).getTime()
  return s.status === 'active' && Date.now() - last > STALE_DAYS * 86400_000
}

function Author({ s }: { s: Skill }) {
  return (
    <span className="flex items-center gap-2 text-[12.5px] text-fg-2">
      <span className="text-fg-3">{s.author_kind === 'agent' ? <Bot size={13} /> : <User size={13} />}</span>
      {s.source === 'import' && !s.author ? t('skills.imported') : (s.author ?? '—')}
    </span>
  )
}

export default function Skills() {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const q = useSkills()
  const [tab, setTab] = useState<'all' | 'drafts' | 'unused'>('all')
  const [creating, setCreating] = useState(false)
  const file = useRef<HTMLInputElement>(null)
  const imp = useMutation({
    mutationFn: (skill_md: string) => post<{ id: string }>(`/api/orgs/${org.id}/skills`, { skill_md }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['skills'] })
      nav(`/skills/${r.id}`)
    },
  })
  const all = q.data?.skills ?? []
  const review = (s: Skill) => s.status === 'draft' || !!s.pending
  const rows = all.filter((s) => (tab === 'drafts' ? review(s) : tab === 'unused' ? stale(s) : true))
  const drafts = all.filter(review).length

  return (
    <Page>
      <PageHeader
        title={t('skills.title')}
        subtitle={t('skills.subtitle')}
        actions={
          q.data?.can_create && (
            <>
              <input
                ref={file}
                type="file"
                accept=".md,text/markdown"
                className="hidden"
                onChange={async (e) => {
                  const f = e.target.files?.[0]
                  e.target.value = ''
                  if (f) imp.mutate(await f.text())
                }}
              />
              <Button icon={<FileUp size={15} />} onClick={() => file.current?.click()} disabled={imp.isPending}>
                {t('skills.import')}
              </Button>
              <Button variant="primary" icon={<Plus size={15} />} onClick={() => setCreating(true)}>
                {t('skills.new')}
              </Button>
            </>
          )
        }
      />
      <ErrorText error={imp.error} />
      <div className="mt-6">
        <Tabs
          value={tab}
          onChange={setTab}
          tabs={[
            { id: 'all', label: `${t('skills.all')} · ${all.length}` },
            { id: 'drafts', label: drafts ? `${t('skills.drafts')} · ${drafts}` : t('skills.drafts') },
            { id: 'unused', label: t('skills.unused') },
          ]}
        />
      </div>
      <Panel className="mt-4">
        {q.data && rows.length === 0 ? (
          <Empty title={tab === 'drafts' ? t('skills.noDrafts') : tab === 'unused' ? t('skills.noUnused') : t('skills.none')}>{tab === 'all' && t('skills.noneBody')}</Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('skills.skill')}</Th>
                <Th className="w-[170px]">{t('skills.source')}</Th>
                <Th className="w-[90px]">{t('skills.agents')}</Th>
                <Th className="w-[140px]">{t('skills.used')}</Th>
              </tr>
            </thead>
            <tbody>
              {rows.map((s) => (
                <tr key={s.id} className="cursor-pointer hover:bg-surface/50" onClick={() => nav(`/skills/${s.id}`)}>
                  <Td>
                    <span className="flex items-center gap-2">
                      <RowLink to={`/skills/${s.id}`} className="font-mono text-[13px] font-medium">
                        {s.name}
                      </RowLink>
                      {s.status === 'draft' && <Tag tone="warn">{t('skills.draft')}</Tag>}
                      {s.pending && <Tag tone="warn">{t('skills.changeProposed')}</Tag>}
                      {s.learned_from && <span title={t('skills.learnedTitle')}><Tag>{t('skills.learned')}</Tag></span>}
                    </span>
                    <span className="mt-0.5 block truncate text-[12.5px] text-fg-3">{s.description}</span>
                  </Td>
                  <Td>
                    <Author s={s} />
                  </Td>
                  <Td className="font-mono text-[12.5px] text-fg-2">{s.status === 'draft' ? '—' : s.agent_count}</Td>
                  <Td className="font-mono text-[12.5px] text-fg-2">{s.use_count ? `${s.use_count} · ${ago(s.last_used_at)}` : t('skills.never')}</Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
      <p className="mt-4 text-[12.5px] text-fg-3">{tab === 'unused' ? t('skills.unusedHelp', { n: STALE_DAYS }) : t('skills.help')}</p>
      {creating && <NewSkill onClose={() => setCreating(false)} />}
    </Page>
  )
}

function NewSkill({ onClose }: { onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const [f, setF] = useState({ name: '', description: '', body: '' })
  const create = useMutation({
    mutationFn: () => post<{ id: string }>(`/api/orgs/${org.id}/skills`, f),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['skills'] })
      nav(`/skills/${r.id}`)
    },
  })
  return (
    <Modal
      title={t('skills.new')}
      onClose={onClose}
      width={640}
      footer={
        <>
          <ErrorText error={create.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={create.isPending || !f.name || !f.description || !f.body} onClick={() => create.mutate()}>
            {t('skills.create')}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t('skills.name')} hint={t('skills.nameHint')}>
          <Input mono autoFocus value={f.name} placeholder="deploy-preview" onChange={(e) => setF({ ...f, name: e.target.value.toLowerCase().replace(/[^a-z0-9-]/g, '-') })} />
        </Field>
        <Field label={t('skills.description')} hint={t('skills.descriptionHint')}>
          <Input value={f.description} onChange={(e) => setF({ ...f, description: e.target.value })} />
        </Field>
        <Field label={t('skills.body')}>
          <Textarea rows={12} className="font-mono text-[12.5px]" value={f.body} placeholder={t('skills.bodyPlaceholder')} onChange={(e) => setF({ ...f, body: e.target.value })} />
        </Field>
      </div>
    </Modal>
  )
}

export function SkillPage() {
  const { id } = useParams()
  const qc = useQueryClient()
  const nav = useNavigate()
  const q = useQuery({ queryKey: ['skill', id], queryFn: () => api<SkillDetail>(`/api/skills/${id}`) })
  const s = q.data
  const [f, setF] = useState({ name: '', description: '', body: '' })
  useEffect(() => {
    if (s) setF({ name: s.name, description: s.pending?.description ?? s.description, body: s.pending?.body ?? s.body })
  }, [s])
  const done = () => {
    qc.invalidateQueries({ queryKey: ['skills'] })
    qc.invalidateQueries({ queryKey: ['skill', id] })
  }
  const dirty = !!s && (f.name !== s.name || f.description !== (s.pending?.description ?? s.description) || f.body !== (s.pending?.body ?? s.body))
  const save = useMutation({ mutationFn: () => patch(`/api/skills/${id}`, f), onSuccess: done })
  const publish = useMutation({
    mutationFn: async () => {
      if (dirty && !s?.pending) await patch(`/api/skills/${id}`, f)
      await post(`/api/skills/${id}/publish`)
      if (dirty && s?.pending) await patch(`/api/skills/${id}`, f)
    },
    onSuccess: done,
  })
  const discard = useMutation({
    mutationFn: () => post<{ deleted: boolean }>(`/api/skills/${id}/discard`),
    onSuccess: (r) => {
      done()
      if (r.deleted) nav('/skills')
    },
  })
  const remove = useMutation({
    mutationFn: () => del(`/api/skills/${id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['skills'] })
      nav('/skills')
    },
  })
  if (!s) return <Page>{q.error ? <ErrorText error={q.error} /> : null}</Page>
  const review = s.status === 'draft' || !!s.pending
  const err = save.error ?? publish.error ?? discard.error ?? remove.error

  return (
    <Page>
      <PageHeader
        crumbs={[{ label: t('skills.title'), onClick: () => nav('/skills') }, { label: s.name }]}
        title={<span className="font-mono">{s.name}</span>}
        status={s.status === 'draft' ? <Status status="pending" label={t('skills.draft')} /> : s.pending ? <Status status="pending" label={t('skills.changeProposed')} /> : undefined}
        actions={
          <>
            <a href={`/api/skills/${s.id}/export`} download>
              <Button icon={<Download size={15} />}>{t('skills.export')}</Button>
            </a>
            {s.can_edit && review && (
              <Button icon={<Trash2 size={15} />} onClick={() => discard.mutate()} disabled={discard.isPending}>
                {t('skills.discard')}
              </Button>
            )}
            {s.can_edit && !review && (
              <Button icon={<Trash2 size={15} />} onClick={async () => (await askConfirm(t('skills.deleteConfirm', { name: s.name }), t('common.delete'))) && remove.mutate()}>
                {t('common.delete')}
              </Button>
            )}
            {s.can_edit && (review ? !s.pending : true) && (
              <Button variant={review ? 'secondary' : 'primary'} disabled={!dirty || save.isPending} onClick={() => save.mutate()}>
                {t('common.save')}
              </Button>
            )}
            {s.can_edit && review && (
              <Button variant="primary" icon={<Check size={15} />} onClick={() => publish.mutate()} disabled={publish.isPending}>
                {t('skills.publish')}
              </Button>
            )}
          </>
        }
      />
      <ErrorText error={err} />
      <div className="mt-6 grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_340px] items-start gap-6">
        <div className="flex flex-col gap-4">
          {review && (
            <div className="flex items-center gap-3 rounded-ui border border-warn/70 px-4 py-3 text-[13px] text-fg-2">
              <Bot size={15} className="shrink-0 text-warn" />
              {s.pending ? t('skills.pendingNote', { agent: s.pending.agent ?? '—' }) : t('skills.draftNote', { agent: s.author ?? '—' })}
            </div>
          )}
          {s.learned_from && (
            <Link to={`/chat/${s.learned_from}`} className="flex items-center gap-3 rounded-ui border border-line px-4 py-3 text-[13px] text-fg-2 hover:text-fg">
              <GraduationCap size={15} className="shrink-0 text-fg-3" />
              {t('skills.learnedNote')}
              <ArrowUpRight size={14} className="ml-auto text-fg-3" />
            </Link>
          )}
          <Panel title="SKILL.md">
            <div className="flex flex-col gap-3 p-4">
              <div className="grid grid-cols-1 sm:grid-cols-[220px_1fr] gap-3">
                <Field label={t('skills.name')}>
                  <Input mono value={f.name} disabled={!s.can_edit || !!s.pending} onChange={(e) => setF({ ...f, name: e.target.value })} />
                </Field>
                <Field label={t('skills.description')}>
                  <Input value={f.description} disabled={!s.can_edit} onChange={(e) => setF({ ...f, description: e.target.value })} />
                </Field>
              </div>
              <Textarea
                value={f.body}
                readOnly={!s.can_edit}
                onChange={(e) => setF({ ...f, body: e.target.value })}
                className="min-h-[460px] font-mono text-[12.5px] leading-relaxed"
              />
            </div>
          </Panel>
        </div>
        <div className="flex flex-col gap-6">
          <Panel title={t('skills.details')}>
            <Detail label={t('skills.source')} value={<Author s={s} />} sub={dateTime(s.created_at)} />
            <Detail label={t('skills.used')} value={s.use_count ? t('skills.usedTimes', { n: s.use_count, when: ago(s.last_used_at) }) : t('skills.never')} />
            <Detail label={t('skills.size')} value={t('skills.sizeValue', { chars: f.body.length.toLocaleString(), tokens: Math.ceil(f.body.length / 4).toLocaleString() })} last />
          </Panel>
          <Panel title={t('skills.agents')}>
            {s.status === 'draft' ? (
              <p className="px-4 py-3 text-[12.5px] text-fg-3">{t('skills.draftAgents')}</p>
            ) : s.agents.length === 0 ? (
              <p className="px-4 py-3 text-[12.5px] text-fg-3">{t('skills.noAgents')}</p>
            ) : (
              s.agents.map((a) => (
                <Link key={a.id} to={`/agents/${a.id}`} className="flex items-center gap-3 border-b border-line px-4 py-2.5 text-[13.5px] last:border-0 hover:bg-surface/50">
                  <Bot size={14} className="text-fg-3" />
                  {a.name}
                  <span className="ml-auto text-[12px] text-fg-3">{a.all ? t('skills.viaAll') : t('skills.chosen')}</span>
                </Link>
              ))
            )}
          </Panel>
        </div>
      </div>
    </Page>
  )
}

function Detail({ label, value, sub, last }: { label: string; value: React.ReactNode; sub?: string; last?: boolean }) {
  return (
    <div className={last ? 'px-4 py-3' : 'border-b border-line px-4 py-3'}>
      <p className="text-[12px] text-fg-3">{label}</p>
      <div className="mt-1 text-[13.5px]">{value}</div>
      {sub && <p className="mt-0.5 text-[12px] text-fg-3">{sub}</p>}
    </div>
  )
}
