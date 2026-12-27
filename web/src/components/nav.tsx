/** Where the panel goes: one list for the sidebar, the phone's tab bar and its More page. */
import { useQueryClient } from '@tanstack/react-query'
import { AtSign, BookOpen, Bot, Database, FileClock, HardDrive, KeyRound, LayoutDashboard, LayoutGrid, Lock, Mail, MessageCircle, Palette, Puzzle, Server, Settings, Shapes, ShieldCheck, Timer, Users, Wrench, type LucideIcon } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { post } from '../api'
import { useOrg } from '../ctx'
import { askText } from './dialogs'
import { t } from '../i18n'
import { useLook } from '../look/look'
import { usePendingApprovals } from './Approval'
import { ICONS } from './widget/icons'
import { useRooms } from '../rooms'

/** Where the source of this version is. The license (AGPL, section 13) has a changed version offer its own here. */
export const SOURCE_URL = 'https://github.com/PIXELZX0/genesis-x'

export interface NavEntry {
  to: string
  icon: LucideIcon
  label: string
  /** Matches only the path itself (the home page is a prefix of every other). */
  end?: boolean
  badge?: number
  /** What the number counts, read out after the label. */
  badgeLabel?: string
  tone?: 'warn' | 'ink'
}

export function useNavEntries() {
  const { me, org } = useOrg()
  const waiting = usePendingApprovals().data?.filter((a) => a.can_decide).length
  const { pages } = useLook()
  const unread = useRooms().data?.reduce((n, r) => n + r.unread, 0)

  /** Where people go most, on the phone's tab bar too. */
  const primary: NavEntry[] = [
    { to: '/', end: true, icon: LayoutGrid, label: t('nav.overview') },
    { to: '/chat', icon: MessageCircle, label: t('nav.chat'), badge: unread, badgeLabel: t('nav.unread', { n: unread ?? 0 }), tone: 'ink' },
    { to: '/agents', icon: Bot, label: t('nav.agents') },
    { to: '/approvals', icon: ShieldCheck, label: t('nav.approvals'), badge: waiting, badgeLabel: t('nav.waiting', { n: waiting ?? 0 }), tone: 'warn' },
  ]
  const build: NavEntry[] = [
    { to: '/skills', icon: BookOpen, label: t('nav.skills') },
    { to: '/artifacts', icon: Shapes, label: t('nav.artifacts') },
    { to: '/widgets', icon: LayoutDashboard, label: t('nav.widgets') },
    { to: '/accounts', icon: AtSign, label: t('nav.accounts') },
    { to: '/computers', icon: Server, label: t('nav.vms') },
    { to: '/automation', icon: Timer, label: t('nav.automation') },
    // Pages of plugins.
    ...pages.filter((p) => p.menu).map((p) => ({ to: `/p/${p.plugin}/${p.name}`, icon: (p.icon && ICONS[p.icon]) || Puzzle, label: p.title })),
  ]
  const workspace: NavEntry[] = [
    { to: '/members', icon: Users, label: t('nav.members') },
    { to: '/providers', icon: Wrench, label: t('nav.providers') },
    { to: '/plugins', icon: Puzzle, label: t('nav.plugins') },
    { to: '/email', icon: Mail, label: t('nav.email') },
    { to: '/vault', icon: Lock, label: t('nav.vault') },
    { to: '/storage', icon: Database, label: t('nav.storage') },
    { to: '/keys', icon: KeyRound, label: t('nav.keys') },
    { to: '/themes', icon: Palette, label: t('nav.themes') },
  ]
  const admin: NavEntry[] = [
    ...(me.is_superadmin ? [{ to: '/nodes', icon: HardDrive, label: t('nav.nodes') }] : []),
    ...(org.role !== 'member' ? [{ to: '/audit', icon: FileClock, label: t('nav.audit') }] : []),
    ...(me.is_superadmin ? [{ to: '/settings', icon: Settings, label: t('nav.settings') }] : []),
  ]
  return { primary, build, workspace, admin }
}

/** What the account menu does, wherever it shows. */
export function useAccountActions() {
  const { setOrg } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  return {
    async logout() {
      await post('/api/auth/logout')
      qc.clear()
      nav('/login')
    },
    async newOrg() {
      const name = (await askText({ title: t('menu.newOrg'), label: t('menu.orgNamePrompt'), action: t('common.create') }))?.trim()
      if (!name) return false
      const o = await post<{ id: string }>('/api/orgs', { name })
      await qc.invalidateQueries({ queryKey: ['me'] })
      setOrg(o.id)
      return true
    },
  }
}
