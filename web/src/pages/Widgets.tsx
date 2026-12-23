import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowRight, MessageCircle, RefreshCw, Smartphone, Sparkles, Terminal, Trash2, TriangleAlert, X } from 'lucide-react'
import { useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { api, del, patch, post, type Agent, type CustomWidget } from '../api'
import { Character } from '../components/Character'
import { Page } from '../components/Page'
import { Button, cx, ErrorText, Field, Input, Modal, PageHeader, Segmented, Select, Tag, Textarea } from '../components/ui'
import { families, HOME_FAMILIES, WidgetView, type Family } from '../components/widget/Widget'
import { SAMPLES } from '../components/widget/samples'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t, type Key } from '../i18n'
import { Components, useWidgetComponents } from './WidgetComponents'

export const widgetsKey = (org: string) => ['widgets', org]

export function useWidgets() {
  const { org } = useOrg()
  return useQuery({ queryKey: widgetsKey(org.id), queryFn: () => api<CustomWidget[]>(`/api/orgs/${org.id}/widgets`), refetchInterval: 60_000 })
}

/** The size a widget is shown in on its card: its first Home Screen size. */
export const mainFamily = (w: CustomWidget): Family => families(w.layout).find((f) => HOME_FAMILIES.includes(f)) ?? families(w.layout)[0]

const agentName = (w: CustomWidget) => w.agent?.name ?? t('widgets.agentGone')

/** What the person asks an agent to make: a widget (with an idea, and components to use) or a component. */
type Making = { idea?: string; use?: string[]; component?: boolean }

/** Custom widgets: what agents made for the signed-in person, for their Home Screen, Lock Screen and Mac desktop; and the components they are made of. */
export default function Widgets() {
  const list = useWidgets()
  const [making, setMaking] = useState<Making | null>(null)
  const [params, setParams] = useSearchParams()
  const tab = params.get('tab') === 'components' ? 'components' : 'widgets'
  const open = params.get('open')
  const setOpen = (id: string | null) => setParams(id ? { open: id } : {}, { replace: true })
  const [tip, setTip] = useState(() => localStorage.getItem('gx.widgets.tip') !== 'off')
  const shown = list.data?.find((w) => w.id === open)
  const none = list.data?.length === 0

  return (
    <Page>
      <PageHeader
        title={t('nav.widgets')}
        subtitle={t(tab === 'components' ? 'widgets.componentsSubtitle' : 'widgets.subtitle')}
        actions={
          tab === 'components' ? (
            <Button variant="primary" icon={<Sparkles size={15} />} onClick={() => setMaking({ component: true })}>
              {t('widgets.makeComponent')}
            </Button>
          ) : (
            !none && (
              <Button variant="primary" icon={<Sparkles size={15} />} onClick={() => setMaking({})}>
                {t('widgets.make')}
              </Button>
            )
          )
        }
      />
      <Segmented
        className="mt-5"
        label={t('nav.widgets')}
        value={tab}
        onChange={(v) => setParams(v === 'components' ? { tab: v } : {}, { replace: true })}
        options={[
          { id: 'widgets', label: t('nav.widgets') },
          { id: 'components', label: t('widgets.components') },
        ]}
      />
      {tab === 'widgets' && <ErrorText error={list.error} />}
      {tab === 'components' ? (
        <Components open={params.get('component')} onOpen={(c) => setParams(c ? { tab, component: c } : { tab }, { replace: true })} onUse={(name) => setMaking({ use: [name] })} />
      ) : none ? (
        <EmptyWidgets onMake={(idea) => setMaking({ idea })} />
      ) : (
        <div className="mt-6 flex flex-col gap-4">
          {tip && list.data && (
            <div className="flex items-start gap-3 rounded-ui border border-line bg-surface px-4 py-3">
              <Smartphone size={16} className="mt-0.5 shrink-0 text-fg-2" />
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-medium">{t('widgets.tipTitle')}</p>
                <p className="mt-0.5 text-[12.5px] leading-[1.45] text-fg-2">{t('widgets.tipBody')}</p>
              </div>
              <button className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => (localStorage.setItem('gx.widgets.tip', 'off'), setTip(false))} aria-label={t('common.close')}>
                <X size={14} />
              </button>
            </div>
          )}
          <div className="flex flex-wrap items-start gap-4">
            {list.data?.map((w) => <WidgetCard key={w.id} w={w} onOpen={() => setOpen(w.id)} />)}
          </div>
        </div>
      )}
      {making && <MakeWidget {...making} onClose={() => setMaking(null)} />}
      {shown && <WidgetDetail w={shown} onClose={() => setOpen(null)} />}
    </Page>
  )
}

function Meta({ w }: { w: CustomWidget }) {
  if (w.last_error && w.refresh)
    return (
      <p className="flex items-center gap-1.5 truncate font-mono text-[11.5px] text-err" title={w.last_error}>
        <TriangleAlert size={12} className="shrink-0" /> {t('widgets.refreshFailed')}
      </p>
    )
  return (
    <p className="truncate font-mono text-[11.5px] text-fg-3">
      {w.refresh?.every_minutes ? t('widgets.every', { n: w.refresh.every_minutes }) : t('widgets.setBy', { agent: agentName(w) })} · {ago(w.data_updated_at)}
    </p>
  )
}

function WidgetCard({ w, onOpen }: { w: CustomWidget; onOpen: () => void }) {
  const family = mainFamily(w)
  return (
    <button onClick={onOpen} className={cx('cursor-pointer overflow-hidden rounded-ui border border-line text-left hover:border-line-strong', family === 'small' ? 'w-[190px]' : family === 'extra_large' ? 'w-[747px]' : 'w-[370px]')}>
      <div className="flex justify-center border-b border-line bg-[#101012] p-4">
        <WidgetView layout={w.layout} data={w.data} family={family} />
      </div>
      <div className="flex flex-col gap-1 px-4 py-3">
        <div className="flex items-center gap-2">
          <span className="min-w-0 flex-1 truncate text-[14px] font-medium">{w.name}</span>
          {w.agent && (
            <span className="flex shrink-0 items-center gap-1.5 text-[12.5px] text-fg-2">
              <Character character={w.agent.character} color={w.agent.character_color} size={18} /> {w.agent.name}
            </span>
          )}
        </div>
        <Meta w={w} />
      </div>
    </button>
  )
}

const IDEAS: Key[] = ['widgets.idea.weather', 'widgets.idea.countdown', 'widgets.idea.ci', 'widgets.idea.server', 'widgets.idea.today', 'widgets.idea.price']

function EmptyWidgets({ onMake }: { onMake: (idea: string) => void }) {
  return (
    <div className="flex flex-col items-center gap-6 pt-16 text-center">
      <div className="pointer-events-none flex items-center gap-4" aria-hidden>
        <div className="opacity-80">
          <WidgetView {...SAMPLES[0]} family="small" />
        </div>
        <WidgetView {...SAMPLES[1]} family="medium" />
        <div className="opacity-80">
          <WidgetView {...SAMPLES[2]} family="small" />
        </div>
      </div>
      <div className="flex flex-col items-center gap-2">
        <p className="text-[18px] font-semibold">{t('widgets.none')}</p>
        <p className="max-w-[520px] text-[13.5px] leading-[1.5] text-fg-2">{t('widgets.noneBody')}</p>
      </div>
      <div className="flex max-w-[680px] flex-wrap justify-center gap-2">
        {IDEAS.map((k) => (
          <button key={k} onClick={() => onMake(t(k))} className="flex cursor-pointer items-center gap-1.5 rounded-full border border-line-strong px-2.5 py-1 text-[12.5px] text-fg-2 hover:text-fg">
            <Sparkles size={12} /> {t(k)}
          </button>
        ))}
      </div>
      <Button variant="primary" icon={<Sparkles size={15} />} onClick={() => onMake('')}>
        {t('widgets.make')}
      </Button>
    </div>
  )
}

const COMPONENT_IDEAS: Key[] = ['widgets.componentIdea.stock', 'widgets.componentIdea.sensor', 'widgets.componentIdea.person', 'widgets.componentIdea.score']

/**
 * Pick an agent and say what the widget should show, or what the component should be; the
 * agent makes it in a new chat. A widget may name components for the agent to use.
 */
export function MakeWidget({ onClose, agentId, idea = '', use = [], component = false }: { onClose: () => void; agentId?: string } & Making) {
  const { org } = useOrg()
  const nav = useNavigate()
  const agents = useQuery({ queryKey: ['agents', org.id], queryFn: () => api<Agent[]>(`/api/orgs/${org.id}/agents`) })
  const [agent, setAgent] = useState(agentId ?? '')
  const [what, setWhat] = useState(idea)
  const [parts, setParts] = useState(use)
  const components = useWidgetComponents(!component)
  const picked = agent || agents.data?.[0]?.id || ''
  const start = useMutation({
    mutationFn: async () => {
      const s = await post<{ id: string }>(`/api/agents/${picked}/sessions`)
      const text = [t(component ? 'widgets.componentPrompt' : 'widgets.prompt', { what: what.trim() }), parts.length > 0 && t('widgets.promptUse', { names: parts.join(', ') })].filter(Boolean).join('\n\n')
      await post(`/api/sessions/${s.id}/messages`, { text, images: [], attachments: [] })
      return s
    },
    onSuccess: (s) => nav(`/chat/${s.id}`),
  })
  const shell = agents.data?.find((a) => a.id === picked)?.tools.includes('shell')
  return (
    <Modal
      title={t(component ? 'widgets.makeComponent' : 'widgets.makeTitle')}
      subtitle={t(component ? 'widgets.makeComponentSubtitle' : 'widgets.makeSubtitle')}
      onClose={onClose}
      width={600}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" icon={<ArrowRight size={14} />} disabled={!picked || !what.trim() || start.isPending} onClick={() => start.mutate()}>
            {t('widgets.startChat')}
          </Button>
        </>
      }
    >
      <Field group label={t('widgets.agent')} hint={shell === false && !component ? t('widgets.noShell') : undefined}>
        <div className="flex flex-wrap gap-2">
          {agents.data?.map((a) => (
            <button
              key={a.id}
              onClick={() => setAgent(a.id)}
              className={cx('flex cursor-pointer items-center gap-2 rounded-ui border px-2.5 py-1.5 text-[13px]', a.id === picked ? 'border-fg bg-surface text-fg' : 'border-line-strong text-fg-2 hover:text-fg')}
            >
              <Character character={a.character} color={a.character_color} size={20} /> {a.name}
            </button>
          ))}
        </div>
      </Field>
      <Field label={t(component ? 'widgets.componentWhat' : 'widgets.what')}>
        <Textarea rows={3} value={what} autoFocus placeholder={t(component ? 'widgets.componentWhatPlaceholder' : 'widgets.whatPlaceholder')} onChange={(e) => setWhat(e.target.value)} />
      </Field>
      <Field group label={t('widgets.ideas')}>
        <div className="flex flex-wrap gap-2">
          {(component ? COMPONENT_IDEAS : IDEAS).map((k) => (
            <button key={k} onClick={() => setWhat(t(k))} className={cx('flex cursor-pointer items-center gap-1.5 rounded-full border px-2.5 py-1 text-[12.5px]', what === t(k) ? 'border-fg text-fg' : 'border-line-strong text-fg-2 hover:text-fg')}>
              <Sparkles size={12} /> {t(k)}
            </button>
          ))}
        </div>
      </Field>
      {!component && !!components.data?.length && (
        <Field group label={t('widgets.useComponents')} hint={t('widgets.useComponentsHint')}>
          <div className="flex flex-wrap gap-2">
            {components.data.map((c) => {
              const on = parts.includes(c.name)
              return (
                <button
                  key={c.id ?? c.name}
                  aria-pressed={on}
                  title={c.builtin ? undefined : c.description}
                  onClick={() => setParts(on ? parts.filter((p) => p !== c.name) : [...parts, c.name])}
                  className={cx('cursor-pointer rounded-[4px] border px-2 py-0.5 font-mono text-[11.5px]', on ? 'border-fg text-fg' : 'border-line-strong text-fg-2 hover:text-fg')}
                >
                  {c.name}
                </button>
              )
            })}
          </div>
        </Field>
      )}
      <ErrorText error={start.error} />
    </Modal>
  )
}

const EVERY = [1, 5, 15, 30, 60, 180, 360, 720, 1440]

function everyLabel(m: number) {
  return m === 1 ? t('widgets.everyMinute') : m < 60 ? t('widgets.everyMinutes', { n: m }) : m === 1440 ? t('widgets.everyDay') : t('widgets.everyHours', { n: m / 60 })
}

/** A widget: its preview in each size, its data and how it is refreshed. */
export function WidgetDetail({ w, onClose }: { w: CustomWidget; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const fams = families(w.layout)
  const [family, setFamily] = useState<Family>(mainFamily(w))
  const [name, setName] = useState(w.name)
  const done = () => qc.invalidateQueries({ queryKey: widgetsKey(org.id) })
  const save = useMutation({ mutationFn: (b: Record<string, unknown>) => patch<CustomWidget>(`/api/widgets/${w.id}`, b), onSuccess: done })
  const refresh = useMutation({ mutationFn: () => post<CustomWidget>(`/api/widgets/${w.id}/refresh`), onSuccess: done })
  const remove = useMutation({ mutationFn: () => del(`/api/widgets/${w.id}`), onSuccess: () => (done(), onClose()) })
  const close = () => {
    if (name.trim() && name.trim() !== w.name) save.mutate({ name: name.trim() })
    onClose()
  }
  return (
    <Modal
      title={w.name}
      subtitle={[w.description, w.agent && t('widgets.madeBy', { agent: agentName(w) })].filter(Boolean).join(' · ')}
      onClose={close}
      width={640}
      footer={
        <>
          <Button variant="danger" icon={<Trash2 size={14} />} disabled={remove.isPending} onClick={() => confirm(t('widgets.deleteConfirm', { name: w.name })) && remove.mutate()}>
            {t('common.delete')}
          </Button>
          <span className="flex-1" />
          {w.session_id && (
            <Button icon={<MessageCircle size={14} />} onClick={() => nav(`/chat/${w.session_id}`)}>
              {t('widgets.openChat')}
            </Button>
          )}
          <Button variant="primary" onClick={close}>
            {t('common.done')}
          </Button>
        </>
      }
    >
      <Field label={t('col.name')}>
        <Input value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <div className="flex flex-col gap-3">
        <div className="flex items-center gap-3">
          {fams.length > 1 && <Segmented options={fams.map((f) => ({ id: f, label: t(`widgets.size.${f}` as Key) }))} value={family} onChange={setFamily} />}
          <span className="flex-1" />
          <span className="font-mono text-[11.5px] text-fg-3">{t('widgets.updated', { ago: ago(w.data_updated_at) })}</span>
        </div>
        <div className="flex justify-center overflow-x-auto rounded-ui border border-line bg-[#101012] py-6">
          <WidgetView layout={w.layout} data={w.data} family={family} scale={family === 'extra_large' ? 0.8 : 1} />
        </div>
      </div>
      {!!w.components?.length && (
        <Field group label={t('widgets.components')}>
          <div className="flex flex-wrap gap-2">
            {w.components.map((c) => (
              <Tag key={c}>{c}</Tag>
            ))}
          </div>
        </Field>
      )}
      <Field group label={t('widgets.data')} hint={t('widgets.dataHint')}>
        <pre className="max-h-[180px] overflow-auto rounded-ui border border-line bg-bg px-3 py-2.5 font-mono text-[12px] leading-[1.5] text-fg-2">{JSON.stringify(w.data, null, 2)}</pre>
      </Field>
      <Field group label={t('widgets.refresh')} hint={w.refresh ? t('widgets.refreshHint', { agent: agentName(w) }) : t('widgets.noRefresh', { agent: agentName(w) })}>
        {w.refresh && (
          <div className="flex flex-col gap-3 rounded-ui border border-line p-3">
            <div className="flex min-w-0 items-center gap-2">
              <Terminal size={14} className="shrink-0 text-fg-2" />
              <code className="min-w-0 truncate font-mono text-[12.5px]" title={w.refresh.command}>
                {w.refresh.command}
              </code>
              {w.refresh.computer?.name && <Tag>{w.refresh.computer.name}</Tag>}
            </div>
            <div className="flex items-center gap-3">
              <Select aria-label={t('widgets.refresh')} className="w-[200px]" value={w.refresh.every_minutes ?? 0} onChange={(e) => save.mutate({ every_minutes: Number(e.target.value) || null })}>
                {EVERY.map((m) => (
                  <option key={m} value={m}>
                    {everyLabel(m)}
                  </option>
                ))}
                <option value={0}>{t('widgets.paused')}</option>
              </Select>
              {w.refresh.next_at && w.refresh.every_minutes && (
                <span className="font-mono text-[11.5px] text-fg-3">{t('widgets.next', { time: new Date(w.refresh.next_at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }) })}</span>
              )}
              <span className="flex-1" />
              <Button size="sm" icon={<RefreshCw size={13} className={refresh.isPending ? 'animate-spin' : undefined} />} disabled={refresh.isPending} onClick={() => refresh.mutate()}>
                {t('widgets.refreshNow')}
              </Button>
            </div>
            {w.last_error && <p className="rounded-ui border border-err/40 bg-err/10 px-3 py-2 font-mono text-[12px] break-words whitespace-pre-wrap text-err">{w.last_error}</p>}
          </div>
        )}
      </Field>
      <ErrorText error={save.error ?? refresh.error ?? remove.error} />
    </Modal>
  )
}
