import { Check, ChevronDown, ChevronRight, ChevronsUpDown, Code, KeyRound, Languages, LogOut, PanelLeftClose, PanelLeftOpen, Plus } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { NavLink, matchPath, useLocation } from 'react-router-dom'
import { useOrg } from '../ctx'
import { cx, Segmented } from './ui'
import { LANGS, t, tr, useLang } from '../i18n'
import { LogoMark } from './Logo'
import { SOURCE_URL, useAccountActions, useNavEntries, type NavEntry } from './nav'
import { Passkeys } from './Passkeys'

function Item({ entry: { to, icon: Icon, label, end, badge, badgeLabel, tone } }: { entry: NavEntry }) {
  return (
    <NavLink to={to} end={end} className={({ isActive }) => cx('flex h-[34px] shrink-0 items-center gap-3 overflow-hidden rounded-ui px-3 text-[14px] whitespace-nowrap focus-visible:outline-offset-[-2px] pointer-coarse:h-11', isActive ? 'bg-surface font-medium text-fg' : 'text-fg-2 hover:text-fg')}>
      <span className="relative shrink-0 text-fg-2">
        <Icon size={17} aria-hidden />
        {!!badge && <span className={cx('absolute -top-0.5 -right-1 size-[7px] rounded-full transition-opacity expanded:opacity-0', tone === 'ink' ? 'bg-ink' : 'bg-warn')} />}
      </span>
      {label}
      {!!badge && (
        <>
          <span aria-hidden className={cx('ml-auto rounded-full px-1.5 font-mono text-[11px] leading-[18px]', tone === 'ink' ? 'bg-ink text-on-ink' : 'bg-warn/15 text-warn')}>
            {badge}
          </span>
          <span className="sr-only">, {badgeLabel}</span>
        </>
      )}
    </NavLink>
  )
}

/** A group heading that folds its items away; a thin rule while the rail is collapsed. */
function Section({ label, open, count, onToggle }: { label: string; open: boolean; count: number; onToggle: () => void }) {
  return (
    <button type="button" onClick={onToggle} aria-expanded={open} className="group relative mt-4 mb-0.5 flex h-6 w-full shrink-0 cursor-pointer items-center rounded-[4px] text-left">
      <span className="absolute inset-x-2 top-1/2 h-px bg-line transition-opacity expanded:opacity-0" />
      <span className="flex w-full items-center gap-1.5 px-3 whitespace-nowrap opacity-0 transition-opacity expanded:opacity-100 expanded:delay-100">
        <span className="label-caps !text-[10.5px] leading-4 group-hover:!text-fg-2">{label}</span>
        {!open && <span className="font-mono text-[10.5px] text-fg-3">{count}</span>}
        <span className="ml-auto text-fg-3 group-hover:text-fg-2">{open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}</span>
      </span>
    </button>
  )
}

const FOLDED = 'gx.nav.folded'

/** The categories folded away, kept in this browser. */
function useFolded() {
  const [folded, setFolded] = useState<string[]>(() => {
    try {
      const v = JSON.parse(localStorage.getItem(FOLDED) ?? '[]')
      return Array.isArray(v) ? v : []
    } catch {
      return []
    }
  })
  const toggle = (id: string) =>
    setFolded((f) => {
      const next = f.includes(id) ? f.filter((x) => x !== id) : [...f, id]
      localStorage.setItem(FOLDED, JSON.stringify(next))
      return next
    })
  return [folded, toggle] as const
}

const PINNED = 'gx.nav.pinned'

export function Sidebar() {
  const { me, org, setOrg } = useOrg()
  const { lang, setLang } = useLang()
  const [open, setOpen] = useState(false)
  const [passkeys, setPasskeys] = useState(false)
  // A wide screen has room for the names of the pages; whoever wants the narrow rail folds it once.
  const [pinned, setPinned] = useState(() => (localStorage.getItem(PINNED) ?? (matchMedia('(min-width: 1440px)').matches ? '1' : '0')) === '1')
  const [folded, toggle] = useFolded()
  const { pathname } = useLocation()
  const { primary, build, workspace, admin } = useNavEntries()
  const { logout, newOrg } = useAccountActions()
  const account = useRef<HTMLDivElement>(null)
  const accountButton = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    if (!open) return
    const outside = (e: MouseEvent) => !account.current?.contains(e.target as Node) && setOpen(false)
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      setOpen(false)
      accountButton.current?.focus()
    }
    document.addEventListener('mousedown', outside)
    document.addEventListener('keydown', key)
    return () => {
      document.removeEventListener('mousedown', outside)
      document.removeEventListener('keydown', key)
    }
  }, [open])

  const pin = () => {
    localStorage.setItem(PINNED, pinned ? '0' : '1')
    setPinned(!pinned)
  }
  // A folded category still shows the page you are on.
  const here = (e: NavEntry) => !!matchPath({ path: e.to, end: false }, pathname)
  const group = (id: string, label: string, entries: NavEntry[]) =>
    entries.length > 0 && (
      <>
        <Section label={label} open={!folded.includes(id)} count={entries.length} onToggle={() => toggle(id)} />
        {entries
          .filter((e) => !folded.includes(id) || here(e))
          .map((e) => (
            <Item key={e.to} entry={e} />
          ))}
      </>
    )
  const menuItem = 'flex w-full cursor-pointer items-center gap-2 rounded-[4px] px-3 py-2 text-left text-[13px] hover:bg-raised focus-visible:outline-offset-[-2px]'

  return (
    <aside data-gx="sidebar" aria-label={t('nav.sidebar')} className={cx('relative hidden shrink-0 md:block', pinned ? 'w-[240px]' : 'w-[64px]')}>
     {/* Collapsed to icons; opens over the page (see the `expanded` variant in index.css). */}
     <div data-open={open || undefined} data-pinned={pinned || undefined} className="rail absolute inset-y-0 left-0 z-30 flex w-[64px] flex-col overflow-hidden border-r border-line bg-bg px-3 pt-7 pb-4 transition-[width,box-shadow] duration-200 ease-out hover:delay-100 expanded:w-[240px] expanded:shadow-[12px_0_32px_-8px_rgba(0,0,0,0.6)] data-pinned:!shadow-none">
      <div className="mb-7 flex shrink-0 items-center gap-3 overflow-hidden px-2 whitespace-nowrap">
        <LogoMark className="shrink-0 text-ink" />
        <span className="text-[16px] font-semibold tracking-tight">Genesis X</span>
      </div>
      {/* The list scrolls between the brand and the account when the window is short. */}
      <nav aria-label={t('nav.main')} className="nav-scroll -mx-3 flex min-h-0 flex-1 flex-col gap-1 overflow-x-hidden overflow-y-auto px-3 pb-2">
        {[...primary, ...build].map((e) => (
          <Item key={e.to} entry={e} />
        ))}
        {group('workspace', t('nav.workspace'), workspace)}
        {group('admin', t('nav.admin'), admin)}
      </nav>
      <button type="button" onClick={pin} aria-pressed={pinned} className="mt-2 flex h-[34px] shrink-0 cursor-pointer items-center gap-3 overflow-hidden rounded-ui px-3 text-[13px] whitespace-nowrap text-fg-2 hover:text-fg focus-visible:outline-offset-[-2px] pointer-coarse:h-11">
        {pinned ? <PanelLeftClose size={17} aria-hidden className="shrink-0" /> : <PanelLeftOpen size={17} aria-hidden className="shrink-0" />}
        {t('nav.pin')}
      </button>
      <div ref={account} className="relative shrink-0 pt-1">
        {open && (
          <div className="absolute right-0 bottom-[60px] left-0 z-20 rounded-ui border border-line-strong bg-surface p-1 shadow-xl">
            <p className="label-caps px-3 pt-2 pb-1">{t('menu.organizations')}</p>
            {me.orgs.map((o) => (
              <button key={o.id} type="button" aria-pressed={o.id === org.id} onClick={() => (setOrg(o.id), setOpen(false))} className={cx(menuItem, 'justify-between')}>
                <span className="truncate">{o.name}</span>
                {o.id === org.id && <Check size={14} aria-hidden />}
              </button>
            ))}
            <button type="button" onClick={async () => (await newOrg()) && setOpen(false)} className={cx(menuItem, 'text-fg-2')}>
              <Plus size={14} /> {t('menu.newOrg')}
            </button>
            <div className="my-1 border-t border-line" />
            <div className="flex items-center justify-between gap-2 px-3 py-1.5 text-[13px] text-fg-2">
              <span className="flex items-center gap-2">
                <Languages size={14} /> {t('menu.language')}
              </span>
              <Segmented value={lang} onChange={setLang} options={LANGS} label={t('menu.language')} className="!p-[2px] [&>button]:!px-2 [&>button]:!py-0.5 [&>button]:!text-[12px]" />
            </div>
            <div className="my-1 border-t border-line" />
            <button type="button" onClick={() => (setPasskeys(true), setOpen(false))} className={cx(menuItem, 'text-fg-2')}>
              <KeyRound size={14} /> {t('menu.passkeys')}
            </button>
            <a href={SOURCE_URL} target="_blank" rel="noreferrer" onClick={() => setOpen(false)} className={cx(menuItem, 'text-fg-2')}>
              <Code size={14} /> {t('menu.source')}
            </a>
            <button type="button" onClick={logout} className={cx(menuItem, 'text-fg-2')}>
              <LogOut size={14} /> {t('menu.signOut')}
            </button>
          </div>
        )}
        <button ref={accountButton} type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full cursor-pointer items-center gap-3 overflow-hidden rounded-ui border border-transparent py-2.5 pr-3 pl-1.5 text-left whitespace-nowrap transition-colors hover:bg-surface focus-visible:outline-offset-[-2px] expanded:border-line">
          <span aria-hidden className="flex size-7 shrink-0 items-center justify-center rounded-full bg-raised text-[12px] font-medium">{me.name.slice(0, 1).toUpperCase()}</span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-[13px] font-medium">{me.name}</span>
            <span className="block truncate font-mono text-[11px] text-fg-3 capitalize">
              {org.name} · {tr('role', org.role)}
            </span>
          </span>
          <ChevronsUpDown size={14} aria-hidden className="shrink-0 text-fg-3" />
        </button>
      </div>
     </div>
      {passkeys && <Passkeys onClose={() => setPasskeys(false)} />}
    </aside>
  )
}
