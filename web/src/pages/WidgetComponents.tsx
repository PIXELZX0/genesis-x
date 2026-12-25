import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Blocks, MessageCircle, Sparkles, Trash2 } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { api, del, type WidgetComponent } from '../api'
import { Character } from '../components/Character'
import { askConfirm } from '../components/dialogs'
import { Button, cx, ErrorText, Field, Modal, Tag } from '../components/ui'
import { WidgetView } from '../components/widget/Widget'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'

/** The person's own components, then the built-in ones. */
export function useWidgetComponents(enabled = true) {
  const { org } = useOrg()
  return useQuery({ queryKey: ['widget-components', org.id], queryFn: () => api<WidgetComponent[]>(`/api/orgs/${org.id}/widget-components`), enabled })
}

/** What a component is for; the built-in ones say it in the panel's language. */
const about = (c: WidgetComponent) => {
  const said = c.builtin ? tr('widgets.component', c.name) : c.name
  return said === c.name ? c.description : said
}

/** The parts widgets are made of: those agents made for this person, and the built-in ones. */
export function Components({ open, onOpen, onUse }: { open: string | null; onOpen: (key: string | null) => void; onUse: (name: string) => void }) {
  const list = useWidgetComponents()
  const own = list.data?.filter((c) => !c.builtin) ?? []
  const shown = list.data?.find((c) => (c.id ?? c.name) === open)
  const cards = (components: WidgetComponent[]) => (
    <div className="flex flex-wrap items-start gap-4">
      {components.map((c) => (
        <ComponentCard key={c.id ?? c.name} c={c} onOpen={() => onOpen(c.id ?? c.name)} />
      ))}
    </div>
  )
  return (
    <div className="mt-6 flex flex-col gap-8">
      <ErrorText error={list.error} />
      {list.data && (
        <>
          <section className="flex flex-col gap-3">
            <h2 className="text-[14px] font-medium">{t('widgets.ownComponents')}</h2>
            {own.length ? (
              cards(own)
            ) : (
              <div className="flex items-start gap-3 rounded-ui border border-line bg-surface px-4 py-3">
                <Blocks size={16} className="mt-0.5 shrink-0 text-fg-2" />
                <p className="text-[12.5px] leading-[1.45] text-fg-2">{t('widgets.noComponents')}</p>
              </div>
            )}
          </section>
          <section className="flex flex-col gap-3">
            <h2 className="text-[14px] font-medium">{t('widgets.builtinComponents')}</h2>
            {cards(list.data.filter((c) => c.builtin))}
          </section>
        </>
      )}
      {shown && <ComponentDetail c={shown} onClose={() => onOpen(null)} onUse={() => (onOpen(null), onUse(shown.name))} />}
    </div>
  )
}

function ComponentCard({ c, onOpen }: { c: WidgetComponent; onOpen: () => void }) {
  const family = c.preview?.family ?? 'small'
  const narrow = ['small', 'circular', 'rectangular'].includes(family)
  return (
    <button onClick={onOpen} className={cx('max-w-full cursor-pointer overflow-hidden rounded-ui border border-line text-left hover:border-line-strong', narrow ? 'w-[190px]' : family === 'extra_large' ? 'w-[747px]' : 'w-[370px]')}>
      <div className="flex justify-center overflow-hidden border-b border-line bg-[#101012] p-4">{c.preview && <WidgetView {...c.preview} />}</div>
      <div className="flex flex-col gap-1 px-4 py-3">
        <div className="flex items-center gap-2">
          <span className="min-w-0 flex-1 truncate font-mono text-[13px] font-medium">{c.name}</span>
          {c.agent && <Character character={c.agent.character} color={c.agent.character_color} size={18} />}
        </div>
        <p className="line-clamp-2 min-h-[36px] text-[12.5px] leading-[1.45] text-fg-2">{about(c)}</p>
      </div>
    </button>
  )
}

/** A component: its example drawn, what it takes, the widgets that use it and how it is written. */
function ComponentDetail({ c, onClose, onUse }: { c: WidgetComponent; onClose: () => void; onUse: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const remove = useMutation({
    mutationFn: () => del(`/api/widget-components/${c.id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['widget-components', org.id] })
      qc.invalidateQueries({ queryKey: ['widgets', org.id] })
      onClose()
    },
  })
  const props = Object.entries(c.props).sort(([, a], [, b]) => Number(!!b.required) - Number(!!a.required))
  return (
    <Modal
      title={c.name}
      subtitle={[about(c), c.agent?.name && t('widgets.madeBy', { agent: c.agent.name })].filter(Boolean).join(' · ')}
      onClose={onClose}
      width={640}
      footer={
        <>
          {!c.builtin && (
            <Button variant="danger" icon={<Trash2 size={14} />} disabled={remove.isPending} onClick={async () => (await askConfirm(t('widgets.deleteComponentConfirm', { name: c.name }), t('common.delete'))) && remove.mutate()}>
              {t('common.delete')}
            </Button>
          )}
          <span className="flex-1" />
          {c.session_id && (
            <Button icon={<MessageCircle size={14} />} onClick={() => nav(`/chat/${c.session_id}`)}>
              {t('widgets.openChat')}
            </Button>
          )}
          <Button variant="primary" icon={<Sparkles size={14} />} onClick={onUse}>
            {t('widgets.makeWith')}
          </Button>
        </>
      }
    >
      {c.preview && (
        <div className="flex justify-center overflow-x-auto rounded-ui border border-line bg-[#101012] py-6">
          <WidgetView {...c.preview} scale={c.preview.family === 'extra_large' ? 0.8 : 1} />
        </div>
      )}
      <Field group label={t('widgets.props')} hint={t('widgets.propsHint')}>
        <ul className="flex flex-col divide-y divide-line rounded-ui border border-line">
          {props.map(([name, p]) => (
            <li key={name} className="flex flex-col gap-0.5 px-3 py-2">
              <div className="flex flex-wrap items-baseline gap-x-2">
                <code className="font-mono text-[12.5px]">{name}</code>
                <span className="font-mono text-[11.5px] text-fg-3">{p.options?.join(' | ') ?? p.type}</span>
                <span className="flex-1" />
                <span className="font-mono text-[11.5px] text-fg-3">{p.required ? t('widgets.required') : p.default !== undefined && p.default !== null ? `= ${typeof p.default === 'string' ? p.default : JSON.stringify(p.default)}` : ''}</span>
              </div>
              {p.description && <p className="text-[12px] text-fg-2">{p.description}</p>}
            </li>
          ))}
        </ul>
      </Field>
      {!!c.widgets?.length && (
        <Field group label={t('widgets.usedBy')}>
          <div className="flex flex-wrap gap-2">
            {c.widgets.map((w) => (
              <button key={w.id} className="cursor-pointer" onClick={() => nav(`/widgets?open=${w.id}`)}>
                <Tag className="hover:text-fg">{w.name}</Tag>
              </button>
            ))}
          </div>
        </Field>
      )}
      <Field group label={t('widgets.body')}>
        <pre className="max-h-[200px] overflow-auto rounded-ui border border-line bg-bg px-3 py-2.5 font-mono text-[12px] leading-[1.5] text-fg-2">{JSON.stringify(c.body, null, 2)}</pre>
      </Field>
      <ErrorText error={remove.error} />
    </Modal>
  )
}
