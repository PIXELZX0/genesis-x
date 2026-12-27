import { ChevronLeft, X } from 'lucide-react'
import { useEffect, useState, type ReactNode } from 'react'
import { Button, Segmented, Toggle } from '../../src/components/ui'
import { useOrg } from '../../src/ctx'
import { LANGS, t, useLang } from '../../src/i18n'
import { ALL, api, granted, save, type Saved, type ToBackground } from './env'

const Row = ({ title, sub, children }: { title: ReactNode; sub?: string; children: ReactNode }) => (
  <div className="flex items-center gap-3.5 border-b border-line px-3.5 py-3">
    <div className="min-w-0 flex-1">
      <p className="text-[13.5px] break-words">{title}</p>
      {sub && <p className="mt-1 text-[12px] leading-relaxed text-fg-3">{sub}</p>}
    </div>
    {children}
  </div>
)
const Heading = ({ children }: { children: ReactNode }) => <h2 className="px-3.5 pt-5 pb-1.5 text-[11.5px] text-fg-3">{children}</h2>

export function Settings({ saved, onClose }: { saved: Saved; onClose: () => void }) {
  const { me, org, setOrg } = useOrg()
  const { lang, setLang } = useLang()
  const [shots, setShots] = useState(false)
  useEffect(() => void granted(ALL).then(setShots), [])
  const sites = Object.entries(saved.sites ?? {}).sort(([a], [b]) => a.localeCompare(b))

  async function forget(host: string) {
    const rest = { ...saved.sites }
    delete rest[host]
    await save({ sites: rest })
    const once = ((await api.storage.session.get('once')).once ?? {}) as Record<string, true>
    delete once[host]
    await api.storage.session.set({ once })
    // The browser's own permission too, unless the server or another site on the name needs it.
    const name = (h: string) => new URL(`http://${h}`).hostname
    if ([new URL(saved.server!).host, ...Object.keys(rest)].some((h) => name(h) === name(host))) return
    await api.permissions.remove({ origins: [`http://${name(host)}/*`, `https://${name(host)}/*`] }).catch(() => {})
  }

  return (
    <div className="flex h-full flex-col">
      <header className="flex h-[46px] shrink-0 items-center gap-2 border-b border-line px-2.5">
        <button type="button" className="hit cursor-pointer" aria-label={t('common.close')} onClick={onClose}>
          <ChevronLeft size={20} />
        </button>
        <h1 className="text-[14px] font-semibold">{t('ext.settings')}</h1>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Row title={t('ext.access')} sub={t('ext.accessSub')}>
          <Toggle label={t('ext.access')} checked={!!saved.access} onChange={(access) => void save({ access })} />
        </Row>
        <Row title={t('ext.shots')} sub={t('ext.shotsSub')}>
          <Toggle
            label={t('ext.shots')}
            checked={shots}
            onChange={(on) => void (on ? api.permissions.request({ origins: [ALL] }).then(setShots) : api.permissions.remove({ origins: [ALL] }).then(() => granted(ALL).then(setShots)))}
          />
        </Row>
        <Heading>{t('ext.sites')}</Heading>
        {!sites.length && <p className="px-3.5 py-2 text-[12.5px] text-fg-3">{t('ext.noSites')}</p>}
        {sites.map(([host, a]) => (
          <Row key={host} title={host}>
            <span className={a === 'never' ? 'text-[12.5px] text-err' : 'text-[12.5px] text-fg-2'}>{t(a === 'never' ? 'ext.never' : 'ext.always')}</span>
            <button type="button" className="hit cursor-pointer text-fg-3 hover:text-fg" aria-label={t('ext.forget', { site: host })} onClick={() => void forget(host)}>
              <X size={14} />
            </button>
          </Row>
        ))}
        <Heading>{t('nav.account')}</Heading>
        {me.orgs.length > 1 &&
          me.orgs.map((o) => (
            <Row key={o.id} title={o.name}>
              <input type="radio" name="org" className="accent-ink" aria-label={o.name} checked={o.id === org.id} onChange={() => setOrg(o.id)} />
            </Row>
          ))}
        <Row title={t('menu.language')}>
          <Segmented value={lang} onChange={setLang} options={LANGS} label={t('menu.language')} />
        </Row>
        <Row title={me.name} sub={new URL(saved.server!).host}>
          <Button size="sm" onClick={() => void api.runtime.sendMessage({ type: 'signOut' } satisfies ToBackground)}>
            {t('ext.disconnect')}
          </Button>
        </Row>
      </div>
    </div>
  )
}
