/** The widget an agent made or changed, shown in the chat under its `widget` call. */
import { useQuery } from '@tanstack/react-query'
import { LayoutDashboard, Smartphone } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { api, type CustomWidget } from '../../api'
import { t, type Key } from '../../i18n'
import { Segmented } from '../ui'
import { families, WidgetView, type Family } from './Widget'

type Result = { content: { type: string; text?: string }[] } | undefined
type Live = { result?: { text: string; is_error: boolean } } | undefined

/** The id in a successful create or update result (`widget_id: …`). */
export function widgetId(result: Result, live: Live): string | null {
  const text = result ? result.content.map((p) => p.text ?? '').join('\n') : live?.result && !live.result.is_error ? live.result.text : ''
  return /widget_id: ([0-9a-f-]{36})/.exec(text)?.[1] ?? null
}

export function WidgetCard({ id }: { id: string }) {
  const w = useQuery({ queryKey: ['widget', id], queryFn: () => api<CustomWidget>(`/api/widgets/${id}`), retry: false })
  const [family, setFamily] = useState<Family | null>(null)
  const [how, setHow] = useState(false)
  if (w.isError) return <p className="text-[12.5px] text-fg-3">{t('widgets.gone')}</p>
  if (!w.data) return <div className="h-[120px] w-full max-w-[472px] animate-pulse rounded-[8px] border border-line-strong" />
  const fams = families(w.data.layout)
  const shown = family ?? fams.find((f) => f === 'medium') ?? fams[0]
  return (
    <div className="w-full max-w-[472px] overflow-hidden rounded-[8px] border border-line-strong">
      <div className="flex items-center gap-2 border-b border-line px-3.5 py-2.5">
        <LayoutDashboard size={14} className="text-fg-2" />
        <span className="truncate text-[13px] font-medium">{w.data.name}</span>
        <span className="font-mono text-[11.5px] text-fg-3">{t('widgets.card')}</span>
        <span className="flex-1" />
        {fams.length > 1 && <Segmented options={fams.map((f) => ({ id: f, label: t(`widgets.size.${f}` as Key) }))} value={shown} onChange={setFamily} />}
      </div>
      <div className="flex justify-center overflow-x-auto bg-[#101012] py-5">
        <WidgetView layout={w.data.layout} data={w.data.data} family={shown} scale={shown === 'extra_large' ? 0.6 : 1} />
      </div>
      <div className="flex items-center gap-2 border-t border-line px-3.5 py-2">
        <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-fg-3">
          {w.data.refresh?.every_minutes ? [t('widgets.every', { n: w.data.refresh.every_minutes }), w.data.refresh.computer?.name].filter(Boolean).join(' · ') : t('widgets.setBy', { agent: w.data.agent?.name ?? t('widgets.agentGone') })}
        </span>
        <button onClick={() => setHow(!how)} className="flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-[6px] border border-line-strong px-2.5 text-[12.5px] hover:bg-surface">
          <Smartphone size={13} /> {t('widgets.addToHome')}
        </button>
        <Link to={`/widgets?open=${id}`} className="flex h-7 shrink-0 items-center rounded-[6px] border border-line-strong px-2.5 text-[12.5px] hover:bg-surface">
          {t('widgets.open')}
        </Link>
      </div>
      {how && <p className="border-t border-line px-3.5 py-2.5 text-[12.5px] leading-[1.45] text-fg-2">{t('widgets.addHint')}</p>}
    </div>
  )
}
