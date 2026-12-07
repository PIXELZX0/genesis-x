import type { ReactNode } from 'react'
import { cx } from './ui'

export function Page({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cx('h-full overflow-y-auto px-8 pt-8 pb-10', className)}>{children}</div>
}

export function Stat({ value, label }: { value: ReactNode; label: string }) {
  return (
    <div className="border-l border-line px-8 first:border-l-0 first:pl-0">
      <div className="font-mono text-[24px] leading-tight">{value}</div>
      <div className="mt-1 text-[13px] text-fg-2">{label}</div>
    </div>
  )
}
