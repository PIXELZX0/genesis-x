import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { DEFAULT_MAX_WAIT_SECS, patch, type Provider, type UseLimits } from '../api'
import { compact } from '../format'
import { t, type Key } from '../i18n'
import { Button, ErrorText, Field, Input, Modal } from './ui'

/** The limits set on a provider, in short: "2 at once", "60 req/min". */
export function shortLimits(l: UseLimits): string[] {
  return [
    l.max_concurrent && t('limits.short.concurrent', { n: l.max_concurrent }),
    l.requests_per_minute && t('limits.short.rpm', { n: compact(l.requests_per_minute) }),
    l.tokens_per_minute && t('limits.short.tpm', { n: compact(l.tokens_per_minute) }),
    l.requests_per_day && t('limits.short.rpd', { n: compact(l.requests_per_day) }),
  ].filter((s): s is string => !!s)
}

const FIELDS: { id: Exclude<keyof UseLimits, 'max_wait_secs'>; label: Key; hint: Key }[] = [
  { id: 'max_concurrent', label: 'limits.concurrent', hint: 'limits.concurrentHint' },
  { id: 'requests_per_minute', label: 'limits.rpm', hint: 'limits.rpmHint' },
  { id: 'tokens_per_minute', label: 'limits.tpm', hint: 'limits.tpmHint' },
  { id: 'requests_per_day', label: 'limits.rpd', hint: 'limits.rpdHint' },
]

/** The number typed, thousands separators allowed; undefined when empty. */
const whole = (v: string) => {
  const n = parseInt(v.replace(/[^\d]/g, ''), 10)
  return Number.isFinite(n) ? Math.min(n, 4_000_000_000) : undefined
}

export function ProviderLimitsModal({ provider, onClose }: { provider: Provider; onClose: () => void }) {
  const qc = useQueryClient()
  const [l, setL] = useState<UseLimits>(provider.limits ?? {})
  const save = useMutation({
    // A zero would stop the provider; empty is what "no limit" looks like, so treat it so.
    mutationFn: () => patch(`/api/providers/${provider.id}`, { limits: Object.fromEntries(Object.entries(l).filter(([k, v]) => v !== undefined && (v > 0 || k === 'max_wait_secs'))) }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['providers'] })
      qc.invalidateQueries({ queryKey: ['provider-usage'] })
      onClose()
    },
  })
  return (
    <Modal
      title={t('limits.title', { name: provider.name })}
      subtitle={t('limits.sub')}
      onClose={onClose}
      width={600}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={save.isPending} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        {FIELDS.map((f, i) => (
          <Field key={f.id} label={t(f.label)} hint={t(f.hint)}>
            <Input mono inputMode="numeric" value={l[f.id]?.toLocaleString() ?? ''} placeholder={t('harness.noLimit')} onChange={(e) => setL({ ...l, [f.id]: whole(e.target.value) })} autoFocus={i === 0} />
          </Field>
        ))}
        <Field label={t('limits.wait')} hint={t('limits.waitHint')} className="sm:col-span-2">
          <Input mono inputMode="numeric" value={l.max_wait_secs?.toString() ?? ''} placeholder={String(DEFAULT_MAX_WAIT_SECS)} onChange={(e) => setL({ ...l, max_wait_secs: whole(e.target.value) })} />
        </Field>
      </div>
      <p className="text-[12.5px] leading-relaxed text-fg-3">{t('limits.help')}</p>
      <ErrorText error={save.error} />
    </Modal>
  )
}
