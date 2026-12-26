import type { ReactNode } from 'react'
import { cx } from './ui'

export function Page({ children, className }: { children: ReactNode; className?: string }) {
  return <div data-gx="page" className={cx('h-full overflow-y-auto px-4 pt-5 pb-8 md:px-8 md:pt-8 md:pb-10', className)}>{children}</div>
}
