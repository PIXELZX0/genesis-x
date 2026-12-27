import { ChevronLeft } from 'lucide-react'
import { Link } from 'react-router-dom'
import { t } from '../i18n'
import { roundTool } from './MessageBox'
import { cx } from './ui'

/** The way back from a subagent's session to the chat it works for, at any width. */
export function BackToParent({ parent }: { parent: { id: string; agent: string; title: string } }) {
  const label = t('chat.backToParent', { agent: parent.agent })
  return (
    <Link
      to={`/chat/${parent.id}`}
      aria-label={label}
      title={parent.title ? `${label} · ${parent.title}` : label}
      className="inline-flex size-11 shrink-0 items-center justify-center gap-1.5 rounded-full text-[13px] font-medium text-fg-2 hover:bg-surface hover:text-fg md:h-[34px] md:w-auto md:max-w-[240px] md:rounded-ui md:border md:border-line-strong md:pr-3 md:pl-2 md:pointer-coarse:h-11"
    >
      <ChevronLeft className="size-[22px] shrink-0 md:size-4" aria-hidden />
      <span className="hidden truncate md:inline">{label}</span>
    </Link>
  )
}

/** The way back from an open chat to the list, on a phone. */
export function BackToChats() {
  return (
    <Link to="/chat" aria-label={t('chat.back')} className={cx(roundTool, 'md:hidden')}>
      <ChevronLeft size={22} aria-hidden />
    </Link>
  )
}
