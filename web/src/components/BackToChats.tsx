import { ChevronLeft } from 'lucide-react'
import { Link } from 'react-router-dom'
import { t } from '../i18n'
import { roundTool } from './MessageBox'
import { cx } from './ui'

/** The way back from an open chat to the list, on a phone. */
export function BackToChats() {
  return (
    <Link to="/chat" aria-label={t('chat.back')} className={cx(roundTool, 'md:hidden')}>
      <ChevronLeft size={22} aria-hidden />
    </Link>
  )
}
