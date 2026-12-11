import { cx } from './ui'

/** A selectable card (image, size, VM source) as in the New VM / New agent designs. */
export function Choice({ title, sub, active, onClick, mono }: { title: string; sub: string; active: boolean; onClick: () => void; mono?: boolean }) {
  return (
    <button type="button" onClick={onClick} className={cx('flex flex-1 cursor-pointer flex-col items-start gap-1 rounded-ui border px-3 py-2.5 text-left', active ? 'border-ink' : 'border-line-strong hover:border-fg-3')}>
      <span className={cx('text-[14px]', mono && 'font-mono text-[13px]')}>{title}</span>
      <span className="font-mono text-[11.5px] text-fg-3">{sub}</span>
    </button>
  )
}

export const SIZES = [
  { id: 'small', label: 'Small', cpus: 1, memory_mb: 2048 },
  { id: 'medium', label: 'Medium', cpus: 2, memory_mb: 4096 },
  { id: 'large', label: 'Large', cpus: 4, memory_mb: 8192 },
] as const

/** Limits of a custom size, as the server checks them (whole vCPUs, memory in GB). */
export const CUSTOM_SIZE = { minCpus: 1, maxCpus: 64, minMemoryGb: 0.5, maxMemoryGb: 256 } as const

export function shortImage(img: string | null, defaultImage: string) {
  const full = img ?? defaultImage
  return full.split('/').pop() ?? full
}
