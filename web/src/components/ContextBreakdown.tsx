import { ChevronRight } from 'lucide-react'
import { useState } from 'react'
import type { ContextBreakdown as Breakdown, ContextPartId } from '../api'
import { compact } from '../format'
import { t, tr } from '../i18n'

/** Categorical slots in a fixed order (validated for colour-blind separation on the
 *  panel's surface); the iOS app uses the same order (ContextViews.swift). */
export const CONTEXT_COLORS: Record<ContextPartId, string> = {
  system: '#338ced',
  instructions: '#e76624',
  skills: '#00a888',
  memory: '#d28e05',
  tools: '#e24d8b',
  summary: '#0aac23',
  messages: '#9887ef',
  tool_results: '#eb6263',
}

const pct = (n: number, of: number) => (of > 0 ? (n / of) * 100 : 0)
const share = (n: number, of: number) => {
  const p = pct(n, of)
  return p > 0 && p < 1 ? '<1%' : `${Math.round(p)}%`
}

/** What fills the model's context: one bar split into parts, then the parts with their
 *  tokens and share of the window, then the largest tools (design: web 115). */
export function ContextBreakdown({ context: c }: { context: Breakdown }) {
  const [tools, setTools] = useState(false)
  const parts = c.parts.filter((p) => p.tokens > 0)
  const usedPct = pct(c.used, c.window)
  const segment = (key: string, w: number, style: React.CSSProperties, title: string) =>
    w > 0 && <div key={key} className="h-full min-w-[2px] first:rounded-l-full last:rounded-r-full" style={{ width: `${w}%`, ...style }} title={title} />

  return (
    <div className="flex flex-col gap-3 rounded-ui border border-line p-3">
      <div className="flex items-baseline justify-between gap-2">
        <span className="label-caps">{t('context.title')}</span>
        <span className={usedPct >= c.compact_at * 100 ? 'font-mono text-[11.5px] text-warn' : 'font-mono text-[11.5px] text-fg-2'}>
          {t('context.used', { used: compact(c.used), window: compact(c.window), pct: Math.round(usedPct) })}
        </span>
      </div>
      <div
        className="flex h-2 gap-[2px] overflow-hidden rounded-full bg-line"
        role="img"
        aria-label={[...parts.map((p) => `${tr('context.part', p.id)} ${compact(p.tokens)}`), `${t('context.buffer')} ${compact(c.buffer)}`, `${t('context.free')} ${compact(c.free)}`].join(', ')}
      >
        {parts.map((p) => segment(p.id, pct(p.tokens, c.window), { background: CONTEXT_COLORS[p.id] }, `${tr('context.part', p.id)} · ${compact(p.tokens)}`))}
        {segment('free', pct(c.free, c.window), { background: 'transparent' }, `${t('context.free')} · ${compact(c.free)}`)}
        {segment(
          'buffer',
          pct(c.buffer, c.window),
          { background: 'repeating-linear-gradient(135deg, var(--color-line-strong) 0 2px, transparent 2px 5px)' },
          `${t('context.buffer')} · ${compact(c.buffer)}`,
        )}
      </div>
      <table className="w-full text-[12.5px]">
        <tbody>
          {parts.map((p) => (
            <tr key={p.id}>
              <td className="py-[3px] pr-2">
                <span className="flex items-center gap-2 text-fg-2">
                  <span className="size-2 shrink-0 rounded-[2px]" style={{ background: CONTEXT_COLORS[p.id] }} />
                  {tr('context.part', p.id)}
                </span>
              </td>
              <td className="py-[3px] text-right font-mono text-[12px] tabular-nums">{compact(p.tokens)}</td>
              <td className="w-[44px] py-[3px] text-right font-mono text-[11.5px] text-fg-3 tabular-nums">{share(p.tokens, c.window)}</td>
            </tr>
          ))}
          <tr>
            <td className="py-[3px] pr-2">
              <span className="flex items-center gap-2 text-fg-2">
                <span className="size-2 shrink-0 rounded-[2px] border border-line-strong" />
                {t('context.free')}
              </span>
            </td>
            <td className="py-[3px] text-right font-mono text-[12px] tabular-nums">{compact(c.free)}</td>
            <td className="py-[3px] text-right font-mono text-[11.5px] text-fg-3 tabular-nums">{share(c.free, c.window)}</td>
          </tr>
          <tr>
            <td className="py-[3px] pr-2">
              <span className="flex items-center gap-2 text-fg-2" title={t('context.bufferHint', { pct: Math.round(c.compact_at * 100) })}>
                <span className="size-2 shrink-0 rounded-[2px]" style={{ background: 'repeating-linear-gradient(135deg, #6b6b6b 0 1px, transparent 1px 3px)' }} />
                {t('context.buffer')}
              </span>
            </td>
            <td className="py-[3px] text-right font-mono text-[12px] tabular-nums">{compact(c.buffer)}</td>
            <td className="py-[3px] text-right font-mono text-[11.5px] text-fg-3 tabular-nums">{share(c.buffer, c.window)}</td>
          </tr>
        </tbody>
      </table>
      {c.tools.length > 0 && (
        <div>
          <button className="flex cursor-pointer items-center gap-1 text-[12px] text-fg-2 hover:text-fg" onClick={() => setTools(!tools)} aria-expanded={tools}>
            <ChevronRight size={13} className={tools ? 'rotate-90 transition-transform' : 'transition-transform'} />
            {t('context.largestTools', { n: c.tool_count })}
          </button>
          {tools && (
            <ul className="mt-1.5 flex flex-col gap-1 pl-[17px]">
              {c.tools.map((x) => (
                <li key={x.name} className="flex justify-between gap-2 font-mono text-[11.5px]">
                  <span className="truncate text-fg-2">{x.name}</span>
                  <span className="text-fg-3 tabular-nums">{compact(x.tokens)}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      {!!c.compressed && <p className="text-[12px] text-fg-2">{t('context.compressed', { n: compact(c.compressed) })}</p>}
      <p className="text-[11.5px] leading-snug text-fg-3">
        {c.reported_input_tokens ? t('context.noteReported', { n: compact(c.reported_input_tokens), pct: Math.round(c.compact_at * 100) }) : t('context.note', { pct: Math.round(c.compact_at * 100) })}
      </p>
    </div>
  )
}
