import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, MessageCircle, Shapes, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, del, type ArtifactDetail, type ArtifactInfo } from '../api'
import { ARTIFACT_KINDS, ArtifactFrame, ArtifactView, ShareLabel, kindIcon, kindLabel } from '../components/Artifact'
import { AgentCharacter } from '../components/Character'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, PageHeader, SearchBox, Segmented, Select } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, clock } from '../format'
import { t, tr } from '../i18n'

/** `/artifacts`: what agents made for you, and what others shared with the organization. */
export default function Artifacts() {
  const { org } = useOrg()
  const [scope, setScope] = useState<'mine' | 'shared'>('mine')
  const [q, setQ] = useState('')
  const [kind, setKind] = useState('')
  const list = useQuery({
    queryKey: ['artifacts', org.id, scope, q, kind],
    queryFn: () => api<ArtifactInfo[]>(`/api/orgs/${org.id}/artifacts?scope=${scope}&q=${encodeURIComponent(q)}&kind=${kind}`),
    placeholderData: (p) => p,
  })
  const rows = list.data ?? []
  return (
    <Page>
      <div className="flex flex-col gap-5">
        <PageHeader title={t('nav.artifacts')} subtitle={t('artifacts.subtitle')} />
        <div className="flex flex-wrap items-center gap-3">
          <Segmented value={scope} onChange={setScope} options={[{ id: 'mine', label: t('artifacts.mine') }, { id: 'shared', label: t('artifacts.shared') }]} />
          <SearchBox value={q} onChange={setQ} placeholder={t('artifacts.search')} className="w-[280px]" />
          <Select aria-label={t('artifacts.kind')} value={kind} onChange={(e) => setKind(e.target.value)} className="w-[160px]">
            <option value="">{t('artifacts.allKinds')}</option>
            {ARTIFACT_KINDS.map((k) => (
              <option key={k} value={k}>
                {kindLabel(k)}
              </option>
            ))}
          </Select>
        </div>
        <ErrorText error={list.error} />
        {list.data && rows.length === 0 && (
          <Empty icon={<Shapes size={22} />} title={q || kind ? t('common.tryOtherSearch') : scope === 'mine' ? t('artifacts.noneMine') : t('artifacts.noneShared')}>
            {!q && !kind && scope === 'mine' && <p className="mt-1 max-w-[420px] text-center text-[13px] text-fg-3">{t('artifacts.noneMineHint')}</p>}
          </Empty>
        )}
        <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-4">
          {rows.map((a) => (
            <Card key={a.id} a={a} org={org.name} owner={scope === 'shared'} />
          ))}
        </div>
      </div>
    </Page>
  )
}

function Card({ a, org, owner }: { a: ArtifactInfo; org: string; owner: boolean }) {
  return (
    <Link to={`/artifacts/${a.id}`} className="group flex flex-col overflow-hidden rounded-ui border border-line bg-[#111111] transition-colors hover:border-line-strong" data-testid="artifact-tile">
      {/* A live picture of the document, a quarter of its size; clicks go to the card. */}
      <div className="pointer-events-none relative h-[128px] overflow-hidden border-b border-line bg-white">
        <div className="absolute top-0 left-0 h-[512px] w-[400%] origin-top-left scale-25">
          <ArtifactFrame src={`/api/artifacts/${a.id}/document`} title={a.title} />
        </div>
        <span className="absolute right-2 bottom-2 flex size-7 items-center justify-center rounded-ui border border-line bg-bg/90 text-fg-2">{kindIcon(a.kind, 14)}</span>
      </div>
      <div className="flex flex-col gap-1.5 p-3">
        <p className="truncate text-[13.5px] font-medium">{a.title}</p>
        <p className="flex min-w-0 items-center gap-1.5 font-mono text-[11px] text-fg-3">
          {a.agent.id && <AgentCharacter id={a.agent.id} size={16} />}
          <span className="truncate">
            {[a.agent.name, kindLabel(a.kind, a.language), `v${a.version}`, ago(a.updated_at), owner && a.owner?.name ? t('artifacts.for', { name: a.owner.name }) : ''].filter(Boolean).join(' · ')}
          </span>
        </p>
        <ShareLabel share={a.share} org={org} />
      </div>
    </Link>
  )
}

/** `/artifacts/:id`: one artifact on a page of its own. */
export function ArtifactPage() {
  const { id } = useParams()
  const nav = useNavigate()
  const qc = useQueryClient()
  const [params, setParams] = useSearchParams()
  const a = useQuery({ queryKey: ['artifact', id], queryFn: () => api<ArtifactDetail>(`/api/artifacts/${id}`) })
  const remove = useMutation({
    mutationFn: () => del(`/api/artifacts/${id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['artifacts'] })
      nav('/artifacts')
    },
  })
  const d = a.data
  const v = Number(params.get('v')) || null
  return (
    <div className="flex h-full flex-col gap-5 px-8 pt-8 pb-8">
      <div className="flex flex-col gap-3">
        <Link to="/artifacts" className="flex w-fit items-center gap-1.5 text-[13px] text-fg-2 hover:text-fg">
          <ArrowLeft size={14} /> {t('nav.artifacts')}
        </Link>
        <ErrorText error={a.error} />
        {d && (
          <div className="flex items-end justify-between gap-6">
            <div className="min-w-0">
              <h1 className="truncate text-[22px] font-semibold tracking-tight">{d.title}</h1>
              <p className="mt-1.5 flex min-w-0 items-center gap-1.5 font-mono text-[11.5px] text-fg-3">
                {d.agent.id && <AgentCharacter id={d.agent.id} size={16} />}
                <span className="truncate">
                  {[d.agent.name, kindLabel(d.kind, d.language), tr('artifacts.versions', d.versions.length === 1 ? 'one' : 'other', { n: d.versions.length }), t('artifacts.updated', { when: clock(d.updated_at) }), d.owner?.name ? t('artifacts.for', { name: d.owner.name }) : '', d.session_title ? `“${d.session_title}”` : ''].filter(Boolean).join(' · ')}
                </span>
              </p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              {d.can_open_session && d.session_id && (
                <Button icon={<MessageCircle size={14} />} onClick={() => nav(`/chat/${d.session_id}?artifact=${d.id}`)}>
                  {t('artifacts.openChat')}
                </Button>
              )}
              {d.can_manage && (
                <Button variant="danger" icon={<Trash2 size={14} />} disabled={remove.isPending} onClick={() => confirm(t('artifacts.deleteConfirm', { title: d.title })) && remove.mutate()}>
                  {t('common.delete')}
                </Button>
              )}
            </div>
          </div>
        )}
        <ErrorText error={remove.error} />
      </div>
      {id && !a.error && (
        <ArtifactView
          id={id}
          version={v}
          onVersion={(n) => setParams(n ? { v: String(n) } : {}, { replace: true })}
          className="min-h-0 flex-1 overflow-hidden rounded-ui border border-line"
        />
      )}
    </div>
  )
}
