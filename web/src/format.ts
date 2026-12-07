import { locale, t } from './i18n'

export function ago(iso: string | null | undefined): string {
  if (!iso) return '—'
  const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000)
  if (s < 60) return t('time.s', { n: Math.floor(s) })
  if (s < 3600) return t('time.m', { n: Math.floor(s / 60) })
  if (s < 86400) return t('time.h', { n: Math.floor(s / 3600) })
  return t('time.d', { n: Math.floor(s / 86400) })
}

export function until(iso: string | null | undefined): string {
  if (!iso) return '—'
  const s = (new Date(iso).getTime() - Date.now()) / 1000
  if (s <= 0) return t('time.now')
  if (s < 3600) return t('time.inM', { n: Math.ceil(s / 60) })
  if (s < 86400) return t('time.inHM', { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) })
  return t('time.inD', { n: Math.floor(s / 86400) })
}

export function clock(iso: string | null | undefined): string {
  if (!iso) return '—'
  const d = new Date(iso)
  const today = new Date()
  if (d.toDateString() === today.toDateString()) return d.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit', hour12: false })
  const y = new Date(today)
  y.setDate(today.getDate() - 1)
  if (d.toDateString() === y.toDateString()) return t('time.yesterday')
  return d.toLocaleDateString(locale(), { month: 'short', day: 'numeric' })
}

export function dateTime(iso: string | null | undefined): string {
  if (!iso) return '—'
  return new Date(iso).toLocaleString(locale(), { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false })
}

export function compact(n: number): string {
  if (n >= 1e6) return `${(n / 1e6).toFixed(2).replace(/\.?0+$/, '')}M`
  if (n >= 1e3) return `${(n / 1e3).toFixed(1).replace(/\.0$/, '')}K`
  return String(n)
}

export function mem(mb: number): string {
  return mb >= 1024 ? `${+(mb / 1024).toFixed(1)} GB` : `${mb} MB`
}

export function duration(ms: number | null | undefined): string {
  if (ms == null) return ''
  return ms < 1000 ? `${(ms / 1000).toFixed(1)}s` : ms < 60000 ? `${(ms / 1000).toFixed(1)}s` : t('time.minSec', { m: Math.floor(ms / 60000), s: Math.round((ms % 60000) / 1000) })
}
