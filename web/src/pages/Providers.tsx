import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Copy, Plus, Trash2, Wrench } from 'lucide-react'
import { Fragment, useEffect, useRef, useState } from 'react'
import { forgetAudio, playAudio, readAloud, useAudio } from '../components/Audio'
import { api, del, post, put, type EmbeddingConfig, type PluginProvider, type Provider, type SpeechConfig } from '../api'
import { Choice } from '../components/Choice'
import { ModelRules } from '../components/ModelRules'
import { Page } from '../components/Page'
import { ProviderLimitsModal, shortLimits } from '../components/ProviderLimits'
import { ProviderUsage } from '../components/ProviderUsage'
import { askConfirm } from '../components/dialogs'
import { Select, SuggestInput } from '../components/Select'
import { Button, Dot, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Tag, Td, Textarea, Th, CopyButton, Table, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { kindInfo, kinds, pluginKind, providerLabel, type ProviderKind } from '../providers'
import { t } from '../i18n'

export default function Providers() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [adding, setAdding] = useState(false)
  const [limiting, setLimiting] = useState<Provider | null>(null)
  const [tests, setTests] = useState<Record<string, string | { ok: boolean; text: string }>>({})
  const list = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`) })
  const remove = useMutation({
    mutationFn: (id: string) => del(`/api/providers/${id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['providers', org.id] })
      qc.invalidateQueries({ queryKey: ['model-rules', org.id] })
    },
  })
  async function test(id: string) {
    setTests((s) => ({ ...s, [id]: t('providers.testing') }))
    try {
      const r = await post<{ ok: boolean; error?: string; latency_ms?: number; models?: string[] }>(`/api/providers/${id}/test`)
      setTests((s) => ({ ...s, [id]: r.ok ? { ok: true, text: t('providers.ok', { ms: r.latency_ms ?? 0 }) + (r.models?.length ? t('providers.okModels', { n: r.models.length }) : '') } : { ok: false, text: t('providers.failed', { error: r.error ?? '' }) } }))
    } catch (e) {
      setTests((s) => ({ ...s, [id]: { ok: false, text: t('providers.failed', { error: (e as Error).message }) } }))
    }
  }

  return (
    <Page>
      <PageHeader
        title={t('nav.providers')}
        subtitle={t('providers.subtitle')}
        actions={
          isAdmin && (
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setAdding(true)}>
              {t('providers.add')}
            </Button>
          )
        }
      />
      <ErrorText error={remove.error} />
      <Panel className="mt-6">
        {list.data?.length === 0 ? (
          <Empty icon={<Wrench size={26} />} title={t('providers.none')}>
            {t('providers.noneBody')}
          </Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th className="w-[200px]">{t('col.name')}</Th>
                <Th className="w-[150px]">{t('col.kind')}</Th>
                <Th>{t('col.models')}</Th>
                <Th className="w-[190px]">{t('col.limits')}</Th>
                <Th className="w-[130px]">{t('col.key')}</Th>
                <Th className="w-[70px]">{t('col.agents')}</Th>
                <Th className="w-[220px]" />
              </tr>
            </thead>
            <tbody>
              {list.data?.map((p) => (
                <tr key={p.id}>
                  <Td className="h-[56px]">
                    <div className="truncate">{p.name}</div>
                    {p.base_url && <div className="truncate font-mono text-[11.5px] text-fg-3">{p.base_url}</div>}
                  </Td>
                  <Td className="text-fg-2">
                    <div className="truncate">{providerLabel(p)}</div>
                    {p.plugin && (
                      <div title={p.plugin.name} className={cx('truncate font-mono text-[11.5px]', p.plugin.enabled && !p.plugin.missing ? 'text-fg-3' : 'text-warn')}>
                        {t(!p.plugin.enabled ? 'providers.pluginOff' : p.plugin.missing ? 'providers.pluginMissing' : 'prov.fromPlugin', { name: p.plugin.name })}
                      </div>
                    )}
                    {kindInfo(p.kind)?.only && <div className="truncate font-mono text-[11.5px] text-fg-3">{t(`providers.use.${kindInfo(p.kind)!.only!}`)}</div>}
                    {p.region && <div className="truncate font-mono text-[11.5px] text-fg-3">{p.region}</div>}
                  </Td>
                  <Td>
                    <span className="flex min-w-0 flex-wrap gap-1">
                      {p.models.slice(0, 2).map((m) => (
                        <Tag key={m} className="max-w-full truncate">
                          {m}
                        </Tag>
                      ))}
                      {p.models.length > 2 && <Tag>+{p.models.length - 2}</Tag>}
                    </span>
                  </Td>
                  <Td>
                    <Limits p={p} onEdit={isAdmin ? () => setLimiting(p) : undefined} />
                  </Td>
                  <Td className="font-mono text-[12px] text-fg-3">
                    <div className="truncate" title={p.key_hint ?? undefined}>
                      {p.key_hint ?? '—'}
                    </div>
                  </Td>
                  <Td className="font-mono text-[12.5px]">{p.agent_count}</Td>
                  <Td>
                    {isAdmin && (
                      <span className="flex items-center justify-end gap-2">
                        {tests[p.id] && <TestResult r={tests[p.id]} />}
                        <Button size="sm" onClick={() => test(p.id)}>
                          {t('providers.test')}
                        </Button>
                        <button type="button" title={t('common.delete')} aria-label={`${p.name}: ${t('common.delete')}`} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('providers.deleteConfirm', { name: p.name }), t('common.delete'))) && remove.mutate(p.id)}>
                          <Trash2 size={15} />
                        </button>
                      </span>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
      {list.data && list.data.length > 0 && <ModelRules providers={list.data} isAdmin={isAdmin} />}
      {list.data && list.data.length > 0 && <ProviderUsage providers={list.data} />}
      {list.data && list.data.length > 0 && <Embeddings providers={list.data} isAdmin={isAdmin} />}
      {list.data && list.data.length > 0 && <Speech providers={list.data} isAdmin={isAdmin} />}
      {list.data && list.data.length > 0 && <Voice providers={list.data} isAdmin={isAdmin} />}
      {adding && <AddProvider onClose={() => setAdding(false)} />}
      {limiting && <ProviderLimitsModal provider={limiting} onClose={() => setLimiting(null)} />}
    </Page>
  )
}

/** A provider's limits in short; admins click them to change them. */
function Limits({ p, onEdit }: { p: Provider; onEdit?: () => void }) {
  const set = shortLimits(p.limits)
  const text = set.length > 0 && set.map((s, i) => (
    <Fragment key={i}>
      {i > 0 && ' '}
      <span className="whitespace-nowrap">
        {s}
        {i < set.length - 1 && ' ·'}
      </span>
    </Fragment>
  ))
  if (!onEdit) return <span className="font-mono text-[12px] text-fg-3">{text || '—'}</span>
  return (
    <button type="button" onClick={onEdit} aria-label={t('limits.title', { name: p.name })} className={cx('hit cursor-pointer text-left font-mono text-[12px] hover:text-fg max-md:text-right', text ? 'text-fg-2' : 'text-fg-3 underline decoration-line-strong underline-offset-4')}>
      {text || t('limits.set')}
    </button>
  )
}

function Embeddings({ providers, isAdmin }: { providers: Provider[]; isAdmin: boolean }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const cfg = useQuery({ queryKey: ['embedding', org.id], queryFn: () => api<EmbeddingConfig>(`/api/orgs/${org.id}/embedding`) })
  const [f, setF] = useState<{ credential_id: string; model: string } | null>(null)
  useEffect(() => {
    if (cfg.data && !f) setF({ credential_id: cfg.data.credential_id ?? '', model: cfg.data.model ?? '' })
  }, [cfg.data, f])
  const save = useMutation({
    mutationFn: () => put<{ ok: boolean; dimensions?: number }>(`/api/orgs/${org.id}/embedding`, { credential_id: f?.credential_id || null, model: f?.model.trim() || null }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['embedding', org.id] }),
  })
  const suggested = useSuggestedModels((isAdmin && f?.credential_id) || '', 'embedding')
  const eligible = providers.filter((p) => p.embeds)
  const picked = providers.find((p) => p.id === f?.credential_id)
  const placeholder = (picked && cfg.data?.defaults[picked.kind]) || t('embeddings.modelPh')
  if (!f) return null

  return (
    <Panel className="mt-6" title={t('embeddings.title')} action={<span className="font-mono text-[11px] text-fg-3">{t('embeddings.meta')}</span>} bodyClass="flex flex-col gap-3 p-4">
      {eligible.length === 0 && !f.credential_id ? (
        <p className="text-[13px] text-fg-2">{t('embeddings.none')}</p>
      ) : (
        <form
          className="grid grid-cols-1 items-end sm:grid-cols-[1fr_1fr_auto] gap-3"
          onSubmit={(e) => {
            e.preventDefault()
            save.mutate()
          }}
        >
          <Field label={t('embeddings.provider')}>
            <Select search value={f.credential_id} disabled={!isAdmin} onChange={(id) => setF({ credential_id: id, model: '' })} options={[{ value: '', label: t('embeddings.off') }, ...eligible.map((p) => ({ value: p.id, label: p.name, hint: providerLabel(p) }))]} />
          </Field>
          <Field label={t('embeddings.model')}>
            <SuggestInput mono className="w-full" options={suggested?.models ?? []} value={f.model} disabled={!isAdmin || !f.credential_id} onChange={(model) => setF({ ...f, model })} placeholder={f.credential_id ? placeholder : ''} />
          </Field>
          {isAdmin && (
            <Button variant="primary" type="submit" disabled={save.isPending}>
              {save.isPending ? t('embeddings.checking') : t('common.save')}
            </Button>
          )}
        </form>
      )}
      <ErrorText error={save.error} />
      <p className="text-[12.5px] leading-relaxed text-fg-3">
        {save.data?.dimensions ? t('embeddings.saved', { dims: save.data.dimensions }) : t('embeddings.hint')}
      </p>
    </Panel>
  )
}

/** The models of the right type a provider offers, for a model field to suggest. */
function useSuggestedModels(provider: string, use: 'embedding' | 'speech' | 'voice', model = '') {
  const q = useQuery({
    queryKey: ['suggested-models', provider, use, model],
    queryFn: () => api<{ models: string[]; live_models?: string[]; voices?: { id: string; name: string }[] }>(`/api/providers/${provider}/suggested-models?for=${use}${model ? `&model=${encodeURIComponent(model)}` : ''}`),
    enabled: !!provider,
    staleTime: 5 * 60_000,
  })
  return q.data
}

function Voice({ providers, isAdmin }: { providers: Provider[]; isAdmin: boolean }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const cfg = useQuery({ queryKey: ['speech', org.id], queryFn: () => api<SpeechConfig>(`/api/orgs/${org.id}/speech`) })
  const [f, setF] = useState<{ credential_id: string; model: string; voice: string } | null>(null)
  const saved = cfg.data?.voice
  useEffect(() => {
    if (saved) setF({ credential_id: saved.credential_id ?? '', model: saved.model ?? '', voice: saved.voice ?? '' })
  }, [saved?.credential_id, saved?.model, saved?.voice])
  const save = useMutation({
    mutationFn: () => put<{ ok: boolean; model?: string }>(`/api/orgs/${org.id}/speech/voice`, { credential_id: f!.credential_id || null, model: f!.model, voice: f!.voice }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['speech', org.id] }),
  })
  const sample = useAudio('sample')
  const eligible = providers.filter((p) => p.speaks)
  const picked = eligible.find((p) => p.id === f?.credential_id)
  const model = picked ? f?.model || saved?.defaults[picked.kind]?.model || '' : ''
  const suggested = useSuggestedModels((isAdmin && f?.credential_id) || '', 'voice', model)
  if (!f || !saved) return null
  return (
    <Panel className="mt-6" title={t('tts.title')} action={<span className="font-mono text-[11px] text-fg-3">{t('tts.meta')}</span>} bodyClass="flex flex-col gap-3 p-4">
      {!eligible.length ? (
        <p className="text-[13px] text-fg-2">{t('tts.none')}</p>
      ) : (
        <div className="grid grid-cols-1 items-end gap-3 sm:grid-cols-2 xl:grid-cols-[1.2fr_1fr_1fr_auto]">
          <Field label={t('speech.provider')}>
            <Select search value={f.credential_id} disabled={!isAdmin} onChange={(id) => setF({ credential_id: id, model: '', voice: '' })} options={[{ value: '', label: t('speech.off') }, ...eligible.map((p) => ({ value: p.id, label: p.name, hint: providerLabel(p) }))]} />
          </Field>
          <Field label={t('speech.model')}>
            <SuggestInput mono className="w-full" options={suggested?.models ?? []} value={f.model} disabled={!isAdmin || !f.credential_id} onChange={(m) => setF({ ...f, model: m, voice: '' })} placeholder={f.credential_id ? model || t('tts.modelPh') : ''} />
          </Field>
          <Field label={t('tts.voice')}>
            <SuggestInput mono className="w-full" options={suggested?.voices?.map((v) => v.id) ?? []} value={f.voice} disabled={!isAdmin || !f.credential_id} onChange={(voice) => setF({ ...f, voice })} placeholder={f.credential_id ? t('tts.voicePh') : ''} />
          </Field>
          {isAdmin && (
            <Button variant="primary" onClick={() => save.mutate()} disabled={save.isPending}>
              {t('common.save')}
            </Button>
          )}
        </div>
      )}
      <ErrorText error={save.error} />
      {sample?.state === 'error' && <p className="text-[12.5px] text-err">{sample.error}</p>}
      <p className="text-[12.5px] leading-relaxed text-fg-3">
        {save.data?.model ? t('tts.saved', { model: save.data.model }) + ' ' : ''}
        {t('tts.hint')}
      </p>
      {saved.enabled && (
        <Button
          className="w-fit"
          onClick={() => {
            // Fetched anew each time: the voice may have changed.
            forgetAudio('sample')
            void playAudio('sample', () => readAloud(org.id, t('tts.sampleText')))
          }}
        >
          {sample?.state === 'loading' ? t('chat.preparingAudio') : t('tts.sample')}
        </Button>
      )}
    </Panel>
  )
}

function Speech({ providers, isAdmin }: { providers: Provider[]; isAdmin: boolean }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const cfg = useQuery({ queryKey: ['speech', org.id], queryFn: () => api<SpeechConfig>(`/api/orgs/${org.id}/speech`) })
  const [f, setF] = useState<{ credential_id: string; model: string; live_model: string; language: string } | null>(null)
  useEffect(() => {
    if (cfg.data && !f) setF({ credential_id: cfg.data.credential_id ?? '', model: cfg.data.model ?? '', live_model: cfg.data.live_model ?? '', language: cfg.data.language ?? '' })
  }, [cfg.data, f])
  const save = useMutation({
    mutationFn: () =>
      put<{ ok: boolean; model?: string; live_error?: string | null }>(`/api/orgs/${org.id}/speech`, {
        credential_id: f?.credential_id || null,
        model: f?.model.trim() || null,
        live_model: f?.live_model.trim() || null,
        language: f?.language.trim() || null,
      }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['speech', org.id] }),
  })
  const suggested = useSuggestedModels((isAdmin && f?.credential_id) || '', 'speech')
  const eligible = providers.filter((p) => p.transcribes)
  const picked = providers.find((p) => p.id === f?.credential_id)
  const defaults = picked ? cfg.data?.defaults[picked.kind] : undefined
  if (!f) return null

  return (
    <Panel className="mt-6" title={t('speech.title')} action={<span className="font-mono text-[11px] text-fg-3">{t('speech.meta')}</span>} bodyClass="flex flex-col gap-3 p-4">
      {eligible.length === 0 && !f.credential_id ? (
        <p className="text-[13px] text-fg-2">{t('speech.none')}</p>
      ) : (
        <form
          className="grid grid-cols-1 items-end sm:grid-cols-2 xl:grid-cols-[1.2fr_1fr_1fr_110px_auto] gap-3"
          onSubmit={(e) => {
            e.preventDefault()
            save.mutate()
          }}
        >
          <Field label={t('speech.provider')}>
            <Select search value={f.credential_id} disabled={!isAdmin} onChange={(id) => setF({ ...f, credential_id: id, model: '', live_model: '' })} options={[{ value: '', label: t('speech.off') }, ...eligible.map((p) => ({ value: p.id, label: p.name, hint: providerLabel(p) }))]} />
          </Field>
          <Field label={t('speech.model')}>
            <SuggestInput mono className="w-full" options={suggested?.models ?? []} value={f.model} disabled={!isAdmin || !f.credential_id} onChange={(model) => setF({ ...f, model })} placeholder={f.credential_id ? defaults?.model || t('speech.modelPh') : ''} />
          </Field>
          <Field label={t('speech.liveModel')}>
            <SuggestInput mono className="w-full" options={suggested?.live_models ?? []} value={f.live_model} disabled={!isAdmin || !picked?.transcribes_live} onChange={(live_model) => setF({ ...f, live_model })} placeholder={picked?.transcribes_live ? defaults?.live_model || '' : '—'} />
          </Field>
          <Field label={t('speech.language')}>
            <Input mono value={f.language} disabled={!isAdmin || !f.credential_id} onChange={(e) => setF({ ...f, language: e.target.value })} placeholder={t('speech.languagePh')} maxLength={8} />
          </Field>
          {isAdmin && (
            <Button variant="primary" type="submit" disabled={save.isPending}>
              {save.isPending ? t('embeddings.checking') : t('common.save')}
            </Button>
          )}
        </form>
      )}
      <ErrorText error={save.error} />
      {save.data?.live_error && <p className="text-[12.5px] leading-relaxed text-warn">{t('speech.liveFailed', { error: save.data.live_error })}</p>}
      <p className="text-[12.5px] leading-relaxed text-fg-3">
        {save.data?.model ? t('speech.saved', { model: save.data.model }) + ' ' : ''}
        {t('speech.hint')}{' '}
        {picked && (picked.transcribes_live ? t('speech.liveHint') : t('speech.recordOnly', { name: picked.name }))}
      </p>
    </Panel>
  )
}

function TestResult({ r }: { r: string | { ok: boolean; text: string } }) {
  const text = typeof r === 'string' ? r : r.text
  const tone = typeof r === 'string' ? 'text-fg-3' : r.ok ? 'text-ok' : 'text-err'
  return (
    <span className={`truncate font-mono text-[11.5px] ${tone}`} title={text}>
      {text}
    </span>
  )
}

function AddProvider({ onClose }: { onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [kind, setKind] = useState<ProviderKind>('anthropic')
  const [from, setFrom] = useState<PluginProvider | null>(null)
  const offered = useQuery({ queryKey: ['plugin-providers', org.id], queryFn: () => api<PluginProvider[]>(`/api/orgs/${org.id}/plugin-providers`) })
  const [f, setF] = useState({ name: '', base_url: '', region: '', api_key: '', models: '' })
  const [customBase, setCustomBase] = useState(false)
  const [pasteTokens, setPasteTokens] = useState(false)
  const info = from ? pluginKind(from) : kindInfo(kind)
  const name = f.name.trim() || info.label
  const models = f.models.split(/[\s,]+/).filter(Boolean)
  const done = () => {
    qc.invalidateQueries({ queryKey: ['providers', org.id] })
    onClose()
  }
  const add = useMutation({
    mutationFn: () =>
      post(`/api/orgs/${org.id}/providers`, {
        kind,
        name,
        plugin_id: from?.plugin_id,
        plugin_provider: from?.provider,
        base_url: f.base_url || null,
        region: f.region || null,
        api_key: f.api_key || null,
        models,
      }),
    onSuccess: done,
  })
  const signIn = useChatgptSignIn(org.id, { name, models }, done)
  const deviceFlow = kind === 'chatgpt_codex' && !pasteTokens
  const pick = (k: ProviderKind, plugin: PluginProvider | null = null) => {
    setKind(k)
    setFrom(plugin)
    // An address or a key typed for one provider is never sent to another.
    setF((f) => ({ ...f, base_url: '', region: '', api_key: '' }))
    setCustomBase(false)
    setPasteTokens(false)
    signIn.reset()
    add.reset()
  }
  const secret = info.secret
  return (
    <Modal
      title={t('providers.add')}
      subtitle={t('providers.addSub')}
      onClose={onClose}
      width={600}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          {deviceFlow ? (
            <Button variant="primary" disabled={signIn.busy} onClick={signIn.start}>
              {signIn.code ? t('providers.waiting') : signIn.busy ? t('providers.starting') : t('providers.signIn')}
            </Button>
          ) : (
            <Button variant="primary" disabled={add.isPending} onClick={() => add.mutate()}>
              {add.isPending ? t('providers.adding') : t('providers.add')}
            </Button>
          )}
        </>
      }
    >
      {!!offered.data?.length && (
        <div className="flex flex-col gap-2">
          <span className="text-[13px] text-fg-2">{t('providers.fromPlugins')}</span>
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
            {offered.data.map((p) => (
              <Choice key={`${p.plugin_id} ${p.provider}`} title={p.title} sub={p.plugin} active={from?.plugin_id === p.plugin_id && from.provider === p.provider} onClick={() => pick('plugin', p)} />
            ))}
          </div>
          {from?.description && <p className="text-[12px] text-fg-3">{from.description}</p>}
        </div>
      )}
      <div className="flex flex-col gap-2">
        <span className="text-[13px] text-fg-2">{t(offered.data?.length ? 'providers.builtIn' : 'common.provider')}</span>
        <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
          {kinds().filter((k) => !k.hidden).map((k) => (
            <Choice key={k.id} title={k.label} sub={k.sub} active={kind === k.id} onClick={() => pick(k.id)} />
          ))}
        </div>
      </div>
      <div className="flex flex-col gap-4 sm:flex-row">
        <Field label={t('common.name')} className="flex-1">
          <Input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} placeholder={info.name} />
        </Field>
        {info.region && (
          <Field label={t('providers.region')} className="flex-1">
            <Input mono value={f.region} onChange={(e) => setF({ ...f, region: e.target.value })} placeholder={info.region.placeholder} />
          </Field>
        )}
      </div>
      {info.region && <p className="-mt-2 text-[12px] text-fg-3">{info.region.hint}</p>}
      {(kind === 'openai_compat' || (from && !from.base_url)) && (
        <Field label={t('providers.baseUrl')} hint={from ? undefined : t('providers.baseUrlHint')}>
          <Input mono value={f.base_url} onChange={(e) => setF({ ...f, base_url: e.target.value })} placeholder={from ? 'https://' : 'http://localhost:11434/v1'} />
        </Field>
      )}
      {deviceFlow ? (
        <>
          {signIn.code && (
            <div className="flex flex-col gap-3 rounded-ui border border-line bg-bg p-4">
              <span className="text-[13px] text-fg-2">
                {t('providers.openUrl')
                  .split(/(\{url\})/)
                  .map((part, i) =>
                    part === '{url}' ? (
                      <a key={i} className="text-fg underline underline-offset-4" href={signIn.code!.verification_url} target="_blank" rel="noreferrer">
                        {signIn.code!.verification_url.replace(/^https:\/\//, '')}
                      </a>
                    ) : (
                      part
                    ),
                  )}
              </span>
              <span className="flex items-center gap-3">
                <span className="font-mono text-[22px] font-medium tracking-[0.12em]">{signIn.code.user_code}</span>
                <CopyButton value={signIn.code.user_code} className="cursor-pointer text-[12px] text-fg-3 hover:text-fg">
                  <Copy size={15} aria-label={t('providers.copyCode')} />
                </CopyButton>
              </span>
              <span className="flex items-center gap-1.5 text-[12px] text-fg-3">
                <Dot status="pending" /> {t('providers.waitingSignIn')}
              </span>
            </div>
          )}
          {!signIn.code && <p className="text-[13px] text-fg-2">{t('providers.signInBody')}</p>}
          <button type="button" className="cursor-pointer self-start text-[12.5px] text-fg-2 underline underline-offset-4 hover:text-fg" onClick={() => (signIn.reset(), setPasteTokens(true))}>
            {t('providers.pasteInstead')}
          </button>
          <ErrorText error={signIn.error} />
        </>
      ) : (
        secret && (
          <Field label={secret.optional ? t('providers.optional', { label: secret.label }) : secret.label} hint={secret.hint}>
            {secret.multiline ? (
              <Textarea className="font-mono text-[12.5px]" value={f.api_key} onChange={(e) => setF({ ...f, api_key: e.target.value })} placeholder={secret.placeholder} spellCheck={false} />
            ) : (
              <Input mono type="password" value={f.api_key} onChange={(e) => setF({ ...f, api_key: e.target.value })} placeholder={secret.placeholder} autoComplete="off" />
            )}
          </Field>
        )
      )}
      {kind === 'echo' && <p className="text-[13px] text-fg-2">{t('providers.echoBody', { code: 'run:' })}</p>}
      {info.only && <p className="text-[13px] text-fg-2">{t(info.only === 'embeddings' ? 'prov.onlyEmbeddings' : 'prov.onlySpeech', { name: info.label })}</p>}
      {kind !== 'echo' && !info.only && (
        <Field label={t('col.models')} hint={info.models.hint}>
          <Input mono value={f.models} onChange={(e) => setF({ ...f, models: e.target.value })} placeholder={info.models.placeholder} />
        </Field>
      )}
      {info.base &&
        (customBase ? (
          <Field label={t('providers.baseOptional')} hint={t('providers.leaveEmptyFor', { url: info.base })}>
            <Input mono value={f.base_url} onChange={(e) => setF({ ...f, base_url: e.target.value })} placeholder={info.base} />
          </Field>
        ) : (
          <button type="button" className="cursor-pointer self-start text-[12.5px] text-fg-3 hover:text-fg" onClick={() => setCustomBase(true)}>
            {t('providers.customEndpoint')}
          </button>
        ))}
      {!deviceFlow && <ErrorText error={add.error} />}
    </Modal>
  )
}

interface DeviceCode {
  device_auth_id: string
  user_code: string
  interval: number
  verification_url: string
}

/** ChatGPT device-code sign-in: start, then poll until the server has created the provider. */
function useChatgptSignIn(orgId: string, body: { name: string; models: string[] }, onDone: () => void) {
  const [code, setCode] = useState<DeviceCode | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const latest = useRef({ body, onDone })
  latest.current = { body, onDone }
  useEffect(() => {
    if (!code) return
    let stopped = false
    let timer: ReturnType<typeof setTimeout>
    const deadline = Date.now() + 15 * 60_000
    const tick = async () => {
      if (stopped) return
      if (Date.now() > deadline) {
        setCode(null)
        setBusy(false)
        setError(new Error(t('providers.expired')))
        return
      }
      try {
        const r = await post<{ status: 'pending' | 'done' }>(`/api/orgs/${orgId}/providers/chatgpt/device/poll`, {
          device_auth_id: code.device_auth_id,
          user_code: code.user_code,
          ...latest.current.body,
        })
        if (stopped) return
        if (r.status === 'done') {
          latest.current.onDone()
          return
        }
        timer = setTimeout(tick, Math.max(code.interval, 3) * 1000)
      } catch (e) {
        if (stopped) return
        setCode(null)
        setBusy(false)
        setError(e)
      }
    }
    timer = setTimeout(tick, Math.max(code.interval, 3) * 1000)
    return () => {
      stopped = true
      clearTimeout(timer)
    }
  }, [code, orgId])
  return {
    code,
    busy,
    error,
    start: async () => {
      setBusy(true)
      setError(null)
      try {
        setCode(await post<DeviceCode>(`/api/orgs/${orgId}/providers/chatgpt/device`))
      } catch (e) {
        setBusy(false)
        setError(e)
      }
    },
    reset: () => {
      setCode(null)
      setBusy(false)
      setError(null)
    },
  }
}
