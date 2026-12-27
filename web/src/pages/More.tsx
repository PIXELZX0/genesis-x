import { Check, ChevronRight, Code, KeyRound, LogOut, Plus } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { Link, Navigate } from 'react-router-dom'
import { PHONE, useMedia } from '../components/a11y'
import { SOURCE_URL, useAccountActions, useNavEntries, type NavEntry } from '../components/nav'
import { Page } from '../components/Page'
import { Passkeys } from '../components/Passkeys'
import { PageHeader, Segmented, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { LANGS, t, tr, useLang } from '../i18n'

const row = 'flex min-h-[52px] w-full cursor-pointer items-center gap-3 px-4 py-2 text-left text-[15px] active:bg-raised'

function Group({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section aria-labelledby={id} className="mt-7">
      <h2 id={id} className="mb-2 px-1 text-[13px] font-medium text-fg-2">
        {title}
      </h2>
      <div className="divide-y divide-line overflow-hidden rounded-card border border-line bg-surface">{children}</div>
    </section>
  )
}

/** Everything the phone's tab bar has no room for, and the account. */
export default function More() {
  const { me, org, setOrg } = useOrg()
  const { lang, setLang } = useLang()
  const { build, workspace, admin } = useNavEntries()
  const { logout, newOrg } = useAccountActions()
  const [passkeys, setPasskeys] = useState(false)
  // A wider window has all of this in the sidebar.
  if (!useMedia(PHONE)) return <Navigate to="/" replace />
  const links = (entries: NavEntry[]) =>
    entries.map((e) => (
      <Link key={e.to} to={e.to} className={row}>
        <e.icon size={19} aria-hidden className="shrink-0 text-fg-2" />
        <span className="min-w-0 flex-1 truncate">{e.label}</span>
        <ChevronRight size={16} aria-hidden className="shrink-0 text-fg-3" />
      </Link>
    ))
  return (
    <Page>
      <PageHeader title={t('nav.more')} subtitle={`${me.name} · ${org.name} · ${tr('role', org.role)}`} />
      <Group id="more-build" title={t('nav.build')}>
        {links(build)}
      </Group>
      <Group id="more-workspace" title={t('nav.workspace')}>
        {links(workspace)}
      </Group>
      {admin.length > 0 && (
        <Group id="more-admin" title={t('nav.admin')}>
          {links(admin)}
        </Group>
      )}
      <Group id="more-orgs" title={t('menu.organizations')}>
        {me.orgs.map((o) => (
          <button key={o.id} type="button" aria-pressed={o.id === org.id} onClick={() => setOrg(o.id)} className={row}>
            <span className="min-w-0 flex-1 truncate">{o.name}</span>
            {o.id === org.id && <Check size={17} aria-hidden className="shrink-0" />}
          </button>
        ))}
        <button type="button" onClick={newOrg} className={cx(row, 'text-fg-2')}>
          <Plus size={18} aria-hidden /> {t('menu.newOrg')}
        </button>
      </Group>
      <Group id="more-account" title={t('nav.account')}>
        <div className={cx(row, 'cursor-default justify-between active:bg-transparent')}>
          <span>{t('menu.language')}</span>
          <Segmented value={lang} onChange={setLang} options={LANGS} label={t('menu.language')} />
        </div>
        <button type="button" onClick={() => setPasskeys(true)} className={row}>
          <KeyRound size={18} aria-hidden className="text-fg-2" /> {t('menu.passkeys')}
        </button>
        <a href={SOURCE_URL} target="_blank" rel="noreferrer" className={row}>
          <Code size={18} aria-hidden className="text-fg-2" /> {t('menu.source')}
        </a>
        <button type="button" onClick={logout} className={row}>
          <LogOut size={18} aria-hidden className="text-fg-2" /> {t('menu.signOut')}
        </button>
      </Group>
      {passkeys && <Passkeys onClose={() => setPasskeys(false)} />}
    </Page>
  )
}
