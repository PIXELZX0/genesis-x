import { useQueryClient } from '@tanstack/react-query'
import { BookOpen, Bot, Database, Lock, ChevronsUpDown, FileClock, HardDrive, KeyRound, LayoutGrid, LogOut, Mail, MessageCircle, Plus, Puzzle, Server, Settings, ShieldCheck, Timer, Users, Wrench, Check, Languages, KeyRound as PasskeyIcon } from 'lucide-react'
import { useState } from 'react'
import { NavLink, useNavigate } from 'react-router-dom'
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
    <NavLink to={to} end={end} className={({ isActive }) => cx('flex h-[34px] items-center gap-3 rounded-ui px-3 text-[14px]', isActive ? 'bg-surface font-medium text-fg' : 'text-fg-2 hover:text-fg')}>
      <span className="text-fg-2">{icon}</span>
      {label}
      {!!badge && <span className={cx('ml-auto rounded-full px-1.5 font-mono text-[11px] leading-[18px]', tone === 'ink' ? 'bg-ink text-on-ink' : 'bg-warn/15 text-warn')}>{badge}</span>}
    </NavLink>
  )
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
    <aside className="flex w-[240px] shrink-0 flex-col border-r border-line px-4 pt-7 pb-4">
      <div className="mb-7 flex items-center gap-3 px-2">
        <LogoMark className="text-ink" />
        <span className="text-[16px] font-semibold tracking-tight">Genesis X</span>
      </div>
      <nav className="flex flex-col gap-1">
        <Item to="/" end icon={<LayoutGrid size={I} />} label={t('nav.overview')} />
        <Item to="/agents" icon={<Bot size={I} />} label={t('nav.agents')} />
        <Item to="/skills" icon={<BookOpen size={I} />} label={t('nav.skills')} />
        <Item to="/chat" icon={<MessageCircle size={I} />} label={t('nav.chat')} badge={unread} tone="ink" />
        <Item to="/computers" icon={<Server size={I} />} label={t('nav.vms')} />
        <Item to="/automation" icon={<Timer size={I} />} label={t('nav.automation')} />
        <Item to="/approvals" icon={<ShieldCheck size={I} />} label={t('nav.approvals')} badge={approvals.data?.filter((a) => a.can_decide).length} />
        <p className="label-caps mt-5 mb-1.5 px-3 !text-[10.5px]">{t('nav.workspace')}</p>
        <Item to="/members" icon={<Users size={I} />} label={t('nav.members')} />
        <Item to="/providers" icon={<Wrench size={I} />} label={t('nav.providers')} />
        <Item to="/plugins" icon={<Puzzle size={I} />} label={t('nav.plugins')} />
        <Item to="/email" icon={<Mail size={I} />} label={t('nav.email')} />
        <Item to="/vault" icon={<Lock size={I} />} label={t('nav.vault')} />
        <Item to="/storage" icon={<Database size={I} />} label={t('nav.storage')} />
        <Item to="/keys" icon={<KeyRound size={I} />} label={t('nav.keys')} />
        {(me.is_superadmin || org.role !== 'member') && <p className="label-caps mt-5 mb-1.5 px-3 !text-[10.5px]">{t('nav.admin')}</p>}
        {me.is_superadmin && <Item to="/nodes" icon={<HardDrive size={I} />} label={t('nav.nodes')} />}
        {org.role !== 'member' && <Item to="/audit" icon={<FileClock size={I} />} label={t('nav.audit')} />}
        {me.is_superadmin && <Item to="/settings" icon={<Settings size={I} />} label={t('nav.settings')} />}
      </nav>
      <div className="relative mt-auto">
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
        <button onClick={() => setOpen(!open)} className="flex w-full cursor-pointer items-center gap-3 rounded-ui border border-line px-3 py-2.5 text-left hover:bg-surface">
          <span className="flex size-7 items-center justify-center rounded-full bg-raised text-[12px] font-medium">{me.name.slice(0, 1).toUpperCase()}</span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-[13px] font-medium">{me.name}</span>
            <span className="block truncate font-mono text-[11px] text-fg-3 capitalize">
              {org.name} · {tr('role', org.role)}
            </span>
          </span>
          <ChevronsUpDown size={14} className="text-fg-3" />
        </button>
      </div>
      {passkeys && <Passkeys onClose={() => setPasskeys(false)} />}
    </aside>
  )
}
