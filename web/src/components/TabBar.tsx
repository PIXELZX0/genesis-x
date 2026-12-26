import { Menu } from 'lucide-react'
import { NavLink, matchPath, useLocation } from 'react-router-dom'
import { t } from '../i18n'
import { useNavEntries, type NavEntry } from './nav'
import { cx } from './ui'

/** The phone's navigation: the four places people go most and More, within reach of a thumb. */
export function TabBar() {
  const { primary } = useNavEntries()
  const { pathname } = useLocation()
  // An open chat takes the whole height; its back button leads out.
  if (matchPath('/chat/:id/*', pathname)) return null
  const known = primary.some((e) => matchPath({ path: e.to, end: !!e.end }, pathname))
  const tabs: NavEntry[] = [...primary, { to: '/more', icon: Menu, label: t('nav.more') }]
  return (
    <nav data-gx="tabbar" aria-label={t('nav.main')} className="tab-bar shrink-0 px-3 pt-1.5 pb-[max(0.625rem,env(safe-area-inset-bottom))] md:hidden">
      <ul className="flex rounded-[22px] border border-line bg-surface p-1">
        {tabs.map((e) => {
          // Everything reached through More keeps More lit.
          const more = e.to === '/more' && !known
          return (
            <li key={e.to} className="min-w-0 flex-1">
              <NavLink to={e.to} end={e.end} className={({ isActive }) => cx('flex h-[52px] flex-col items-center justify-center gap-1 rounded-[18px] transition-colors', isActive || more ? 'bg-line text-fg' : 'text-fg-2')}>
                <span className="relative">
                  <e.icon size={20} aria-hidden />
                  {!!e.badge && (
                    <span aria-hidden className={cx('absolute -top-1.5 left-3 min-w-[17px] rounded-full px-1 text-center font-mono text-[10.5px] leading-[17px] font-semibold text-on-ink', e.tone === 'warn' ? 'bg-warn' : 'bg-ink')}>
                      {e.badge > 99 ? '99+' : e.badge}
                    </span>
                  )}
                </span>
                <span className="max-w-full truncate px-0.5 text-[11px] leading-none font-medium">{e.label}</span>
                {!!e.badge && <span className="sr-only">, {e.badgeLabel}</span>}
              </NavLink>
            </li>
          )
        })}
      </ul>
    </nav>
  )
}
