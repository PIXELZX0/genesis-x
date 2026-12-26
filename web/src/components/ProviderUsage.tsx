import { useQuery, useQueryClient } from '@tanstack/react-query'
import { RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { api, ruleProviders, type Provider, type ProviderQuota, type ProviderUsage as Usage, type QuotaWindowKind, type UsageTally, type UseLimits } from '../api'
import { compact, until } from '../format'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'
import { providerLabel } from '../providers'
import { shortLimits } from './ProviderLimits'
import { Panel, cx } from './ui'

/** Fill of a limit meter: grey while there is room, amber from 75%, red from 90% or once the provider refuses. */
function meterColor(used: number, limited: boolean) {
  if (limited || used >= 90) return 'bg-err'
  if (used >= 75) return 'bg-warn'
  return 'bg-fg-2'
}

const WINDOW_ORDER: QuotaWindowKind[] = ['five_hour', 'daily', 'weekly', 'monthly', 'other']

function Meter({ kind, used, resetsAt, limited }: { kind: QuotaWindowKind; used: number; resetsAt?: string; limited: boolean }) {
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-baseline justify-between gap-2 text-[12.5px]">
        <span className="text-fg-2">{tr('usage.window', kind)}</span>
        <span className={cx('font-mono text-[12px]', limited ? 'text-err' : 'text-fg')}>{limited ? t('usage.limited') : `${Math.round(used)}%`}</span>
      </div>
      <div className="h-1.5 overflow-hidden rounded-full bg-line" role="meter" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(used)} aria-label={tr('usage.window', kind)}>
        <div className={cx('h-full rounded-full transition-[width] duration-500', meterColor(used, limited))} style={{ width: `${Math.min(100, Math.max(used > 0 ? 2 : 0, used))}%` }} />
      </div>
      {resetsAt && <span className="font-mono text-[11px] text-fg-3">{t('usage.resets', { when: until(resetsAt) })}</span>}
    </div>
  )
}

function Quota({ q }: { q: ProviderQuota }) {
  const windows = [...q.windows].sort((a, b) => WINDOW_ORDER.indexOf(a.kind) - WINDOW_ORDER.indexOf(b.kind))
  return (
    <div className="flex flex-col gap-3">
      {windows.length > 0 && (
        <div className="grid max-w-[720px] grid-cols-3 gap-4">
          {windows.map((w, i) => (
            <Meter key={i} kind={w.kind} used={w.used_percent} resetsAt={w.resets_at} limited={w.limited} />
          ))}
        </div>
      )}
      {q.balances.length > 0 && (
        <div className="flex flex-wrap gap-x-8 gap-y-2">
          {q.balances.map((b) => (
            <div key={b.currency} className="flex flex-col">
              <span className="text-[12px] text-fg-2">{tr('usage.balance', b.currency)}</span>
              <span className="font-mono text-[15px] text-fg">{b.currency === 'USD' || b.currency === 'BUNDLED_CREDITS' ? `$${b.amount.toFixed(2)}` : b.amount.toFixed(2)}</span>
              {b.resets_at && <span className="font-mono text-[11px] text-fg-3">{t('usage.resets', { when: until(b.resets_at) })}</span>}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

function Tally({ label, u }: { label: string; u: UsageTally }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-[12px] text-fg-3">{label}</span>
      <span className="font-mono text-[12.5px]">{t('usage.requests', { n: u.requests })}</span>
      <span className="font-mono text-[11.5px] text-fg-2 @[60rem]:whitespace-nowrap">{t('chat.tokensInOut', { in: compact(u.input_tokens), out: compact(u.output_tokens) })}</span>
    </div>
  )
}

/** Genesis X's own calls right now and in the last minute, each beside the limit set for it. */
function Load({ load, limits: l }: { load: NonNullable<Usage['load']>; limits: UseLimits }) {
  const part = (label: string, n: number, max?: number) => (
    <span className="whitespace-nowrap">
      {label} <span className={max && n >= max ? 'text-warn' : 'text-fg'}>{compact(n)}</span>
      {max ? `/${compact(max)}` : ''}
    </span>
  )
  return (
    <p className="flex flex-wrap gap-x-5 gap-y-1 font-mono text-[11.5px] text-fg-3">
      {part(t('usage.running'), load.running, l.max_concurrent)}
      {part(t('usage.waiting'), load.waiting)}
      {part(t('usage.minuteRequests'), load.minute_requests, l.requests_per_minute)}
      {part(t('usage.minuteTokens'), load.minute_tokens, l.tokens_per_minute)}
    </p>
  )
}

/** Each chat provider's limits as the provider reports them (ChatGPT/Codex, OpenCode Go,
 *  Venice), and its use counted from Genesis X's own calls (design: web 114). */
export function ProviderUsage({ providers }: { providers: Provider[] }) {
  const qc = useQueryClient()
  const [refreshing, setRefreshing] = useState(false)
  const orgId = useOrg().org.id
  const key = ['provider-usage', orgId]
  const q = useQuery({ queryKey: key, queryFn: () => api<Usage[]>(`/api/orgs/${orgId}/providers/usage`), refetchInterval: 60_000 })
  async function refresh() {
    setRefreshing(true)
    try {
      qc.setQueryData(key, await api<Usage[]>(`/api/orgs/${orgId}/providers/usage?refresh=true`))
    } finally {
      setRefreshing(false)
    }
  }
  const byId = new Map(q.data?.map((u) => [u.id, u]))
  const rows = ruleProviders(providers).filter((p) => byId.has(p.id))
  if (rows.length === 0) return null

  return (
    <Panel
      className="mt-6"
      title={t('usage.title')}
      action={
        <button className="flex cursor-pointer items-center gap-1.5 font-mono text-[11px] text-fg-3 hover:text-fg" onClick={refresh} disabled={refreshing}>
          <RefreshCw size={12} className={refreshing ? 'animate-spin' : undefined} />
          {t('usage.refresh')}
        </button>
      }
      bodyClass="divide-y divide-line"
    >
      {rows.map((p) => {
        const u = byId.get(p.id)!
        return (
          <div key={p.id} className="@container flex flex-col gap-3.5 p-4">
            <div className="flex min-w-0 items-baseline gap-2">
              <span className="truncate text-[13.5px] font-medium">{p.name}</span>
              <span className="truncate text-[12px] text-fg-3">
                {providerLabel(p)}
                {u.quota?.plan && ` · ${u.quota.plan}`}
              </span>
            </div>
            {u.load && shortLimits(p.limits).length > 0 && <Load load={u.load} limits={p.limits} />}
            {/* With room to spare the request counts sit right of the limits (design: web 119). */}
            <div className="flex flex-col gap-3.5 @[60rem]:flex-row @[60rem]:gap-6">
              <div className="min-w-0 @[60rem]:flex-1">
                {u.quota ? (
                  <Quota q={u.quota} />
                ) : u.quota_error ? (
                  <p className="text-[12.5px] text-err">{t('usage.quotaFailed', { error: u.quota_error })}</p>
                ) : (
                  <p className="text-[12.5px] text-fg-3">{t('usage.noQuota')}</p>
                )}
              </div>
              <div className="grid max-w-[720px] grid-cols-3 gap-3 @[60rem]:shrink-0 @[60rem]:grid-cols-[repeat(3,max-content)] @[60rem]:gap-x-6 @[60rem]:self-start @[60rem]:border-l @[60rem]:border-line @[60rem]:pl-6">
                <Tally label={t('usage.last5h')} u={u.usage.five_hours} />
                <Tally label={t('usage.last7d')} u={u.usage.week} />
                <Tally label={t('usage.last30d')} u={u.usage.month} />
              </div>
            </div>
          </div>
        )
      })}
    </Panel>
  )
}
