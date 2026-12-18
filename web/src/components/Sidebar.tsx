import { useQueryClient } from '@tanstack/react-query'
import { BookOpen, Bot, Database, Lock, ChevronsUpDown, FileClock, HardDrive, KeyRound, LayoutGrid, LogOut, Mail, MessageCircle, Plus, Shapes, Puzzle, AtSign, Server, Settings, ShieldCheck, Timer, Users, Wrench, Check, ChevronDown, ChevronRight, Languages, KeyRound as PasskeyIcon, LayoutDashboard } from 'lucide-react'
import { useState } from 'react'
import { NavLink, matchPath, useLocation, useNavigate } from 'react-router-dom'
import { post } from '../api'
import { useOrg } from '../ctx'
import { cx, Segmented } from './ui'
import { LANGS, t, tr, useLang } from '../i18n'
import { LogoMark } from './Logo'
import { Passkeys } from './Passkeys'
import { usePendingApprovals } from '../pages/Approvals'
import { useRoomEvents, useRooms } from '../rooms'

function Item({ to, icon, label, end, badge, tone = 'warn' }: { to: string; icon: React.ReactNode; label: string; end?: boolean; badge?: number; tone?: 'warn' | 'ink' }) {
  return (
    <NavLink to={to} end={end} className={({ isActive }) => cx('flex h-[34px] shrink-0 items-center gap-3 overflow-hidden rounded-ui px-3 text-[14px] whitespace-nowrap', isActive ? 'bg-surface font-medium text-fg' : 'text-fg-2 hover:text-fg')}>
      <span className="relative shrink-0 text-fg-2">
        {icon}
        {!!badge && <span className={cx('absolute -top-0.5 -right-1 size-[7px] rounded-full transition-opacity expanded:opacity-0', tone === 'ink' ? 'bg-ink' : 'bg-warn')} />}
      </span>
      {label}
      {!!badge && <span className={cx('ml-auto rounded-full px-1.5 font-mono text-[11px] leading-[18px]', tone === 'ink' ? 'bg-ink text-on-ink' : 'bg-warn/15 text-warn')}>{badge}</span>}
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
        {!open && <span className="font-mono text-[10.5px] text-fg-3/60">{count}</span>}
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

const I = 17

export function Sidebar() {
  const { me, org, setOrg } = useOrg()
  const { lang, setLang } = useLang()
  const [open, setOpen] = useState(false)
  const [passkeys, setPasskeys] = useState(false)
  const qc = useQueryClient()
  const nav = useNavigate()
  const approvals = usePendingApprovals()
  useRoomEvents()
  const unread = useRooms().data?.reduce((n, r) => n + r.unread, 0)
  const [folded, toggle] = useFolded()
  const { pathname } = useLocation()

  type Entry = { to: string; icon: React.ReactNode; label: string; show?: boolean }
  const workspace: Entry[] = [
    { to: '/members', icon: <Users size={I} />, label: t('nav.members') },
    { to: '/providers', icon: <Wrench size={I} />, label: t('nav.providers') },
    { to: '/plugins', icon: <Puzzle size={I} />, label: t('nav.plugins') },
    { to: '/email', icon: <Mail size={I} />, label: t('nav.email') },
    { to: '/vault', icon: <Lock size={I} />, label: t('nav.vault') },
    { to: '/storage', icon: <Database size={I} />, label: t('nav.storage') },
    { to: '/keys', icon: <KeyRound size={I} />, label: t('nav.keys') },
  ]
  const admin: Entry[] = [
    { to: '/nodes', icon: <HardDrive size={I} />, label: t('nav.nodes'), show: me.is_superadmin },
    { to: '/audit', icon: <FileClock size={I} />, label: t('nav.audit'), show: org.role !== 'member' },
    { to: '/settings', icon: <Settings size={I} />, label: t('nav.settings'), show: me.is_superadmin },
  ].filter((e) => e.show)
  // A folded category still shows the page you are on.
  const here = (e: Entry) => !!matchPath({ path: e.to, end: false }, pathname)
  const group = (id: string, label: string, entries: Entry[]) =>
    entries.length > 0 && (
      <>
        <Section label={label} open={!folded.includes(id)} count={entries.length} onToggle={() => toggle(id)} />
        {entries
          .filter((e) => !folded.includes(id) || here(e))
          .map((e) => (
            <Item key={e.to} to={e.to} icon={e.icon} label={e.label} />
          ))}
      </>
    )

  async function logout() {
    await post('/api/auth/logout')
    qc.clear()
    nav('/login')
  }
  async function newOrg() {
    const name = prompt(t('menu.orgNamePrompt'))
    if (!name) return
    const o = await post<{ id: string }>('/api/orgs', { name })
    await qc.invalidateQueries({ queryKey: ['me'] })
    setOrg(o.id)
    setOpen(false)
  }

  return (
    <aside className="relative w-[64px] shrink-0">
     {/* Collapsed to icons; opens over the page (see the `expanded` variant in index.css). */}
     <div data-open={open || undefined} className="rail absolute inset-y-0 left-0 z-30 flex w-[64px] flex-col overflow-hidden border-r border-line bg-bg px-3 pt-7 pb-4 transition-[width,box-shadow] duration-200 ease-out hover:delay-100 expanded:w-[240px] expanded:shadow-[12px_0_32px_-8px_rgba(0,0,0,0.6)]">
      <div className="mb-7 flex shrink-0 items-center gap-3 overflow-hidden px-2 whitespace-nowrap">
        <LogoMark className="shrink-0 text-ink" />
        <span className="text-[16px] font-semibold tracking-tight">Genesis X</span>
      </div>
      {/* The list scrolls between the brand and the account when the window is short. */}
      <nav className="nav-scroll -mx-3 flex min-h-0 flex-1 flex-col gap-1 overflow-x-hidden overflow-y-auto px-3 pb-2">
        <Item to="/" end icon={<LayoutGrid size={I} />} label={t('nav.overview')} />
        <Item to="/agents" icon={<Bot size={I} />} label={t('nav.agents')} />
        <Item to="/skills" icon={<BookOpen size={I} />} label={t('nav.skills')} />
        <Item to="/chat" icon={<MessageCircle size={I} />} label={t('nav.chat')} badge={unread} tone="ink" />
        <Item to="/artifacts" icon={<Shapes size={I} />} label={t('nav.artifacts')} />
        <Item to="/widgets" icon={<LayoutDashboard size={I} />} label={t('nav.widgets')} />
        <Item to="/accounts" icon={<AtSign size={I} />} label={t('nav.accounts')} />
        <Item to="/computers" icon={<Server size={I} />} label={t('nav.vms')} />
        <Item to="/automation" icon={<Timer size={I} />} label={t('nav.automation')} />
        <Item to="/approvals" icon={<ShieldCheck size={I} />} label={t('nav.approvals')} badge={approvals.data?.filter((a) => a.can_decide).length} />
        {group('workspace', t('nav.workspace'), workspace)}
        {group('admin', t('nav.admin'), admin)}
      </nav>
      <div className="relative shrink-0 pt-2">
        {open && (
          <div className="absolute right-0 bottom-[60px] left-0 z-20 rounded-ui border border-line-strong bg-surface p-1 shadow-xl">
            <p className="label-caps px-3 pt-2 pb-1">{t('menu.organizations')}</p>
            {me.orgs.map((o) => (
              <button key={o.id} onClick={() => (setOrg(o.id), setOpen(false))} className="flex w-full cursor-pointer items-center justify-between rounded-[4px] px-3 py-2 text-left text-[13px] hover:bg-raised">
                <span className="truncate">{o.name}</span>
                {o.id === org.id && <Check size={14} />}
              </button>
            ))}
            <button onClick={newOrg} className="flex w-full cursor-pointer items-center gap-2 rounded-[4px] px-3 py-2 text-[13px] text-fg-2 hover:bg-raised">
              <Plus size={14} /> {t('menu.newOrg')}
            </button>
            <div className="my-1 border-t border-line" />
            <div className="flex items-center justify-between gap-2 px-3 py-1.5 text-[13px] text-fg-2">
              <span className="flex items-center gap-2">
                <Languages size={14} /> {t('menu.language')}
              </span>
              <Segmented value={lang} onChange={setLang} options={LANGS} className="!p-[2px] [&>button]:!px-2 [&>button]:!py-0.5 [&>button]:!text-[12px]" />
            </div>
            <div className="my-1 border-t border-line" />
            <button onClick={() => (setPasskeys(true), setOpen(false))} className="flex w-full cursor-pointer items-center gap-2 rounded-[4px] px-3 py-2 text-[13px] text-fg-2 hover:bg-raised">
              <PasskeyIcon size={14} /> {t('menu.passkeys')}
            </button>
            <button onClick={logout} className="flex w-full cursor-pointer items-center gap-2 rounded-[4px] px-3 py-2 text-[13px] text-fg-2 hover:bg-raised">
              <LogOut size={14} /> {t('menu.signOut')}
            </button>
          </div>
        )}
        <button onClick={() => setOpen(!open)} className="flex w-full cursor-pointer items-center gap-3 overflow-hidden rounded-ui border border-transparent py-2.5 pr-3 pl-1.5 text-left whitespace-nowrap transition-colors hover:bg-surface expanded:border-line">
          <span className="flex size-7 shrink-0 items-center justify-center rounded-full bg-raised text-[12px] font-medium">{me.name.slice(0, 1).toUpperCase()}</span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-[13px] font-medium">{me.name}</span>
            <span className="block truncate font-mono text-[11px] text-fg-3 capitalize">
              {org.name} · {tr('role', org.role)}
            </span>
          </span>
          <ChevronsUpDown size={14} className="shrink-0 text-fg-3" />
        </button>
      </div>
     </div>
      {passkeys && <Passkeys onClose={() => setPasskeys(false)} />}
    </aside>
  )
}
