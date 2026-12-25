import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Bot, ChevronRight, Database, File, Folder, FolderOpen, Info, Pencil, Plus, Trash2, Users, Zap } from 'lucide-react'
import { useState } from 'react'
import { api, del, fileSize, patch, post, type Bucket, type BucketListing, type BucketTest, type SavedFile } from '../api'
import { TeamSelect } from '../components/NewVm'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Button, Dot, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Segmented, Tag, Td, Th, Toggle, Table } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t } from '../i18n'

export const bucketsKey = (org: string) => ['buckets', org]

export function useBuckets() {
  const { org } = useOrg()
  return useQuery({ queryKey: bucketsKey(org.id), queryFn: () => api<Bucket[]>(`/api/orgs/${org.id}/buckets`) })
}

const testText = (r: BucketTest) =>
  r.ok ? t('storage.testOk', { ms: r.latency_ms }) : r.read && !r.write ? t('storage.testReadOnly', { error: r.error ?? '' }) : r.error ?? t('storage.testFailed')

/** S3-compatible buckets: storage agents share. What one agent saves, the others with the bucket find and use. */
export default function Storage() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const list = useBuckets()
  const [editing, setEditing] = useState<Bucket | 'new' | null>(null)
  const [browsing, setBrowsing] = useState<Bucket | null>(null)
  const [result, setResult] = useState<{ name: string; r: BucketTest | null } | null>(null)
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/buckets/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: bucketsKey(org.id) }) })
  const test = useMutation({
    mutationFn: (b: Bucket) => post<BucketTest>(`/api/buckets/${b.id}/test`),
    onMutate: (b) => setResult({ name: b.name, r: null }),
    onSuccess: (r, b) => {
      setResult({ name: b.name, r })
      qc.invalidateQueries({ queryKey: bucketsKey(org.id) })
    },
    onError: (e, b) => setResult({ name: b.name, r: { ok: false, read: false, write: false, entries: 0, latency_ms: 0, error: (e as Error).message } }),
  })
  const canAdd = isAdmin || org.teams.length > 0

  return (
    <Page>
      <PageHeader
        title={t('nav.storage')}
        subtitle={t('storage.subtitle', { org: org.name })}
        actions={
          canAdd && (
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setEditing('new')}>
              {t('storage.add')}
            </Button>
          )
        }
      />
      <ErrorText error={remove.error} />
      <Panel className="mt-6" title={t('storage.buckets')} action={list.data && list.data.length > 0 && <span className="font-mono text-[11px] text-fg-3">{t('storage.count', { n: list.data.length })}</span>}>
        {list.data?.length === 0 ? (
          <Empty icon={<Database size={26} />} title={t('storage.none')}>
            {t('storage.noneBody')}
          </Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('col.name')}</Th>
                <Th className="w-[200px]">{t('storage.location')}</Th>
                <Th className="w-[250px]">{t('col.agents')}</Th>
                <Th className="w-[130px]">{t('storage.checked')}</Th>
                <Th className="w-[200px]" />
              </tr>
            </thead>
            <tbody>
              {list.data?.map((b) => (
                <tr key={b.id}>
                  <Td className="h-[60px]">
                    <div className="flex min-w-0 items-center gap-3">
                      <span className="flex size-[30px] shrink-0 items-center justify-center rounded-ui border border-line bg-surface text-fg-2">
                        <Database size={14} />
                      </span>
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="truncate font-medium">{b.name}</span>
                          {b.team_id && <Tag>{org.teams.find((tm) => tm.id === b.team_id)?.name ?? t('common.team')}</Tag>}
                        </div>
                        <div className="truncate font-mono text-[11.5px] text-fg-3">{b.endpoint.replace(/^https?:\/\//, '')}</div>
                      </div>
                    </div>
                  </Td>
                  <Td>
                    <div className="truncate font-mono text-[12.5px]">
                      {b.bucket}
                      {b.prefix && <span className="text-fg-3">/{b.prefix}</span>}
                    </div>
                    {b.chat_files > 0 ? (
                      <div className="truncate font-mono text-[11.5px] text-warn" title={t('storage.chatFilesMovingHint')}>
                        {t('storage.chatFilesMoving', { n: b.chat_files })}
                      </div>
                    ) : (
                      <div className="truncate font-mono text-[11.5px] text-fg-3">
                        {b.region}
                        {b.path_style && ` · ${t('storage.pathStyleShort')}`}
                      </div>
                    )}
                  </Td>
                  <Td>
                    <span className="flex min-w-0 items-center gap-2">
                      {b.agents_access !== 'none' && (
                        <Tag tone="ok">
                          <span className="flex items-center gap-1">
                            <Users size={11} /> {b.team_id ? t('storage.allInTeam', { team: org.teams.find((tm) => tm.id === b.team_id)?.name ?? t('common.team') }) : t('storage.allAgents')}
                          </span>
                        </Tag>
                      )}
                      {b.agents_access !== 'none' ? (
                        <span className="truncate font-mono text-[11.5px] text-fg-3">
                          {b.agents_access === 'write' ? t('storage.readWrite') : t('storage.readOnly')}
                          {b.agent_count > 0 && ` · +${b.agent_count}`}
                        </span>
                      ) : (
                        <span className="font-mono text-[12.5px] text-fg-2">{t('storage.agentCount', { n: b.agent_count })}</span>
                      )}
                    </span>
                  </Td>
                  <Td>
                    {b.checked_at ? (
                      <span className="flex items-center gap-2 text-[12.5px]" title={b.last_error ?? undefined}>
                        <Dot status={b.last_error ? 'error' : 'online'} />
                        <span className={b.last_error ? 'truncate text-err' : 'text-fg-2'}>{b.last_error ? t('storage.failing') : t('time.ago', { t: ago(b.checked_at) })}</span>
                      </span>
                    ) : (
                      <span className="font-mono text-[12px] text-fg-3">{t('time.never')}</span>
                    )}
                  </Td>
                  <Td>
                    <span className="flex items-center justify-end gap-3">
                      <button title={t('storage.browse')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => setBrowsing(b)}>
                        <FolderOpen size={15} />
                      </button>
                      {b.can_manage && (
                        <>
                          <Button size="sm" icon={<Zap size={12} />} disabled={test.isPending} onClick={() => test.mutate(b)}>
                            {t('storage.test')}
                          </Button>
                          <button title={t('common.edit')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => setEditing(b)}>
                            <Pencil size={14} />
                          </button>
                          <button title={t('common.delete')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('storage.deleteConfirm', { name: b.name, n: b.agent_count }), t('mailhost.disconnect'))) && remove.mutate(b.id)}>
                            <Trash2 size={15} />
                          </button>
                        </>
                      )}
                    </span>
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
        {result && (
          <div className="flex items-center gap-2 border-t border-line px-4 py-3 text-[12.5px] text-fg-2">
            {!result.r ? (
              <span className="text-fg-3">{t('storage.testing', { name: result.name })}</span>
            ) : (
              <>
                <Dot status={result.r.ok ? 'online' : 'error'} />
                <span className={result.r.ok ? '' : 'text-err'}>
                  {result.name}: {testText(result.r)}
                </span>
              </>
            )}
          </div>
        )}
      </Panel>
      <RecentPanel />
      <p className="mt-4 flex items-center gap-2 text-[12.5px] text-fg-3">
        <Info size={14} /> {t('storage.note')}
      </p>
      {editing && <BucketModal bucket={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
      {browsing && <BrowseModal bucket={browsing} onClose={() => setBrowsing(null)} />}
    </Page>
  )
}

/** The files agents saved most recently, with who saved each and their note. */
function RecentPanel() {
  const { org } = useOrg()
  const recent = useQuery({ queryKey: ['bucket-files', org.id], queryFn: () => api<SavedFile[]>(`/api/orgs/${org.id}/bucket-files?limit=10`) })
  const rows = recent.data ?? []
  if (rows.length === 0) return null
  return (
    <Panel className="mt-6" title={t('storage.recent')}>
      {rows.map((f) => (
        <div key={`${f.bucket_id}/${f.key}`} className="flex flex-wrap items-start gap-x-3 gap-y-1 border-b border-line px-4 py-2.5 last:border-b-0 md:flex-nowrap">
          <File size={14} className="mt-0.5 shrink-0 text-fg-3" />
          <div className="min-w-0 flex-1 max-md:basis-4/5">
            <div className="flex min-w-0 items-center gap-2">
              <span className="truncate font-mono text-[12.5px]">{f.key}</span>
              <Tag>{f.bucket}</Tag>
            </div>
            {f.note && <p className="text-[12.5px] text-fg-2">{f.note}</p>}
          </div>
          <span className="flex shrink-0 items-center gap-1.5 text-[12.5px] text-fg-2 max-md:flex-1 max-md:pl-[26px] md:w-[130px]">
            <Bot size={13} className="text-fg-3" />
            <span className="truncate">{f.agent}</span>
          </span>
          <span className="w-[90px] shrink-0 text-right">
            <span className="block text-[12px] text-fg-3">{t('time.ago', { t: ago(f.saved_at) })}</span>
            <span className="block font-mono text-[11.5px] text-fg-3">{fileSize(f.size)}</span>
          </span>
        </div>
      ))}
    </Panel>
  )
}

type Preset = 'aws' | 'r2' | 'minio' | 'other'
const PRESETS: Record<Preset, { endpoint: string; region: string; path_style: boolean }> = {
  aws: { endpoint: 'https://s3.us-east-1.amazonaws.com', region: 'us-east-1', path_style: false },
  r2: { endpoint: 'https://<account-id>.r2.cloudflarestorage.com', region: 'auto', path_style: true },
  minio: { endpoint: 'http://minio.internal:9000', region: 'us-east-1', path_style: true },
  other: { endpoint: 'https://', region: 'us-east-1', path_style: false },
}
const presetOf = (b: Bucket | null): Preset => (!b ? 'aws' : b.endpoint.includes('amazonaws.com') ? 'aws' : b.endpoint.includes('r2.cloudflarestorage.com') ? 'r2' : 'other')

function BucketModal({ bucket, onClose }: { bucket: Bucket | null; onClose: () => void }) {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [preset, setPreset] = useState<Preset>(presetOf(bucket))
  const [f, setF] = useState({
    name: bucket?.name ?? '',
    team_id: bucket?.team_id ?? (isAdmin ? '' : org.teams[0]?.id ?? ''),
    endpoint: bucket?.endpoint ?? PRESETS.aws.endpoint,
    region: bucket?.region ?? PRESETS.aws.region,
    bucket: bucket?.bucket ?? '',
    prefix: bucket?.prefix ?? '',
    path_style: bucket?.path_style ?? false,
    access_key_id: bucket?.access_key_id ?? '',
    secret_access_key: '',
    agents_access: bucket?.agents_access ?? 'none',
  })
  const choose = (p: Preset) => {
    setPreset(p)
    // AWS endpoints carry the region; keep them in step.
    setF({ ...f, ...PRESETS[p], endpoint: p === 'aws' ? `https://s3.${f.region && f.region !== 'auto' ? f.region : 'us-east-1'}.amazonaws.com` : PRESETS[p].endpoint, region: p === 'aws' && f.region && f.region !== 'auto' ? f.region : PRESETS[p].region })
  }
  const setRegion = (region: string) => setF({ ...f, region, endpoint: preset === 'aws' && /^https:\/\/s3\.[a-z0-9-]*\.amazonaws\.com$/.test(f.endpoint) ? `https://s3.${region}.amazonaws.com` : f.endpoint })
  const save = useMutation({
    mutationFn: () => {
      const body = { ...f, name: f.name.trim(), team_id: f.team_id || null, secret_access_key: f.secret_access_key.trim() || undefined }
      return bucket ? patch(`/api/buckets/${bucket.id}`, { ...body, team_id: undefined }) : post<{ id: string }>(`/api/orgs/${org.id}/buckets`, body)
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: bucketsKey(org.id) })
      onClose()
    },
  })
  const ready = f.name.trim() && f.endpoint.trim() && f.bucket.trim() && f.access_key_id.trim() && (bucket || f.secret_access_key.trim())
  return (
    <Modal
      title={bucket ? t('storage.edit', { name: bucket.name }) : t('storage.add')}
      subtitle={t('storage.addSub')}
      width={580}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!ready || save.isPending} onClick={() => save.mutate()}>
            {bucket ? t('common.save') : t('storage.connect')}
          </Button>
        </>
      }
    >
      <Segmented
        className="self-start"
        value={preset}
        onChange={choose}
        options={[
          { id: 'aws', label: 'AWS S3' },
          { id: 'r2', label: 'Cloudflare R2' },
          { id: 'minio', label: 'MinIO' },
          { id: 'other', label: t('storage.otherService') },
        ]}
      />
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('common.name')} hint={t('storage.nameHint')}>
          <Input mono value={f.name} onChange={(e) => setF({ ...f, name: e.target.value.replace(/[^A-Za-z0-9._-]/g, '') })} placeholder="reports" autoFocus maxLength={64} />
        </Field>
        {!bucket ? (
          <Field label={t('common.team')} hint={t('storage.teamHint')}>
            <TeamSelect value={f.team_id} onChange={(team_id) => setF({ ...f, team_id })} allowNone={isAdmin} />
          </Field>
        ) : (
          <div />
        )}
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[minmax(0,1fr)_150px]">
        <Field label={t('storage.endpoint')}>
          <Input mono value={f.endpoint} onChange={(e) => setF({ ...f, endpoint: e.target.value })} />
        </Field>
        <Field label={t('storage.region')}>
          <Input mono value={f.region} onChange={(e) => setRegion(e.target.value.trim())} />
        </Field>
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('storage.bucket')}>
          <Input mono value={f.bucket} onChange={(e) => setF({ ...f, bucket: e.target.value.trim() })} placeholder="my-company-files" />
        </Field>
        <Field label={t('storage.prefix')} hint={t('storage.prefixHint')}>
          <Input mono value={f.prefix} onChange={(e) => setF({ ...f, prefix: e.target.value.trim() })} placeholder="genesis-x/" />
        </Field>
      </div>
      <label className="flex cursor-pointer items-center gap-3">
        <span className="min-w-0 flex-1">
          <span className="block text-[13px] font-medium">{t('storage.pathStyle')}</span>
          <span className="block text-[12px] leading-snug text-fg-3">{t('storage.pathStyleSub')}</span>
        </span>
        <Toggle checked={f.path_style} label={t('storage.pathStyle')} onChange={(path_style) => setF({ ...f, path_style })} />
      </label>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 border-t border-line pt-4">
        <Field label={t('storage.accessKey')}>
          <Input mono value={f.access_key_id} onChange={(e) => setF({ ...f, access_key_id: e.target.value.trim() })} autoComplete="off" />
        </Field>
        <Field label={t('storage.secretKey')} hint={bucket ? t('storage.secretKeep') : t('storage.secretHint')}>
          <Input mono type="password" value={f.secret_access_key} onChange={(e) => setF({ ...f, secret_access_key: e.target.value })} placeholder={bucket ? '••••••••' : ''} autoComplete="new-password" />
        </Field>
      </div>
      <div className="flex flex-col gap-2 border-t border-line pt-4">
        <span className="text-[12px] text-fg-2">{t('col.agents')}</span>
        <Segmented
          className="self-start"
          value={f.agents_access}
          onChange={(agents_access) => setF({ ...f, agents_access })}
          options={[
            { id: 'none', label: t('storage.agentsGiven') },
            { id: 'read', label: t('storage.agentsAllRead') },
            { id: 'write', label: t('storage.agentsAllWrite') },
          ]}
        />
        <p className="text-[12px] leading-snug text-fg-3">{f.agents_access === 'none' ? t('storage.agentsGivenHint') : f.team_id ? t('storage.agentsAllTeamHint') : t('storage.agentsAllHint')}</p>
      </div>
      <ErrorText error={save.error} />
    </Modal>
  )
}

/** Look inside a bucket, a folder at a time. */
function BrowseModal({ bucket, onClose }: { bucket: Bucket; onClose: () => void }) {
  const [prefix, setPrefix] = useState('')
  const [pages, setPages] = useState<string[]>([''])
  const token = pages[pages.length - 1]
  const list = useQuery({
    queryKey: ['bucket-objects', bucket.id, prefix, token],
    queryFn: () => api<BucketListing>(`/api/buckets/${bucket.id}/objects?prefix=${encodeURIComponent(prefix)}${token ? `&token=${encodeURIComponent(token)}` : ''}`),
    retry: false,
  })
  const open = (p: string) => (setPrefix(p), setPages(['']))
  const parts = prefix.split('/').filter(Boolean)
  const d = list.data
  return (
    <Modal title={bucket.name} subtitle={`${bucket.bucket}${bucket.prefix ? `/${bucket.prefix}` : ''}`} width={640} onClose={onClose}>
      <div className="flex flex-wrap items-center gap-1 font-mono text-[12.5px]">
        <button className="hit cursor-pointer text-fg-2 hover:text-fg" onClick={() => open('')}>
          {bucket.bucket}
        </button>
        {parts.map((p, i) => (
          <span key={i} className="flex items-center gap-1">
            <ChevronRight size={12} className="text-fg-3" />
            <button className="hit cursor-pointer text-fg-2 hover:text-fg" onClick={() => open(parts.slice(0, i + 1).join('/') + '/')}>
              {p}
            </button>
          </span>
        ))}
      </div>
      <div className="max-h-[400px] overflow-y-auto rounded-ui border border-line">
        {list.isLoading && <p className="px-3 py-3 text-[13px] text-fg-3">{t('app.loading')}</p>}
        {d && d.folders.length + d.objects.length === 0 && <p className="px-3 py-3 text-[13px] text-fg-3">{t('storage.emptyFolder')}</p>}
        {d?.folders.map((f) => (
          <button key={f} onClick={() => open(f)} className="flex w-full cursor-pointer items-center gap-3 border-b border-line px-3 py-2 text-left last:border-b-0 hover:bg-raised/40">
            <Folder size={14} className="text-fg-2" />
            <span className="truncate font-mono text-[12.5px]">{f.slice(prefix.length)}</span>
          </button>
        ))}
        {d?.objects.map((o) => (
          <div key={o.key} className="flex items-start gap-3 border-b border-line px-3 py-2 last:border-b-0">
            <File size={14} className="mt-0.5 shrink-0 text-fg-3" />
            <span className="min-w-0 flex-1">
              <span className="block truncate font-mono text-[12.5px]">{o.key.slice(prefix.length)}</span>
              {o.saved_by ? (
                <span className="flex min-w-0 items-center gap-1.5 text-[12px]">
                  <Bot size={12} className="shrink-0 text-fg-3" />
                  <span className="shrink-0 text-fg-2">{o.saved_by}</span>
                  {o.note && <span className="truncate text-fg-3" title={o.note}>· {o.note}</span>}
                </span>
              ) : (
                <span className="block text-[12px] text-fg-3">{t('storage.notSavedByAgent')}</span>
              )}
            </span>
            <span className="w-[90px] shrink-0 text-right font-mono text-[11.5px] text-fg-3">
              <span className="block">{fileSize(o.size)}</span>
              <span className="block">{o.modified ? t('time.ago', { t: ago(o.modified) }) : ''}</span>
            </span>
          </div>
        ))}
      </div>
      <div className="flex items-center justify-between">
        <span className="text-[12px] text-fg-3">{t('storage.browseNote')}</span>
        <span className="flex gap-2">
          {pages.length > 1 && (
            <Button size="sm" onClick={() => setPages(pages.slice(0, -1))}>
              {t('storage.prev')}
            </Button>
          )}
          {d?.next && (
            <Button size="sm" onClick={() => setPages([...pages, d.next!])}>
              {t('storage.next')}
            </Button>
          )}
        </span>
      </div>
      <ErrorText error={list.error} />
    </Modal>
  )
}
