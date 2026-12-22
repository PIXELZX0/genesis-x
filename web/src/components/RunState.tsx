import { known, t, tr } from '../i18n'
import { cx } from './ui'

const TONE: Record<string, string> = { running: 'text-run', queued: 'text-run', waiting: 'text-warn', error: 'text-err', failed: 'text-err', idle: 'text-ok', done: 'text-ok', completed: 'text-ok' }

/** Where a run stands, in words; the colour only repeats them. */
export function runState(status: string) {
  const key = `run.${status}`
  return known(key) ? t(key) : tr('status', status)
}

export function RunState({ status, className }: { status: string; className?: string }) {
  return <span className={cx('whitespace-nowrap', TONE[status] ?? 'text-fg-2', className)}>{runState(status)}</span>
}
