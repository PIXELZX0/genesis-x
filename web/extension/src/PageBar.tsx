import { Camera, FileText, Globe } from 'lucide-react'
import { useEffect, useState } from 'react'
import { t } from '../../src/i18n'
import { chatBox, onChatBox } from '../../src/server'
import { pageText } from './actions'
import { ALL, api, granted, isFirefox, pattern, type Clip } from './env'
import { useTab, type Tab } from './hooks'

const fileName = (title: string, ext: string) => `${title.replace(/[\\/:*?"<>|\s]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 60) || 'page'}.${ext}`

/** Puts what was picked on a page into the message being written: a page as a file, a selection as a quote. */
function put(c: Clip) {
  if (c.kind === 'selection') chatBox()?.addText(`${c.text.trim().replace(/^/gm, '> ')}\n> — ${c.title} ${c.url}\n\n`)
  else chatBox()?.addFiles([new File([`# ${c.title}\n${c.url}\n\n${c.text}\n`], fileName(c.title, 'md'), { type: 'text/markdown' })])
}

/** Takes over what the page's menu picked, once a chat is open. */
export function useClip(): boolean {
  const [waits, setWaits] = useState(false)
  useEffect(() => {
    let last = Promise.resolve()
    const take = () =>
      (last = last.then(async () => {
        const { clip } = (await api.storage.session.get('clip')) as { clip?: Clip }
        setWaits(!!clip && !chatBox())
        if (!clip || !chatBox()) return
        await api.storage.session.remove('clip')
        put(clip)
      }))
    const on = (c: object, area: string) => area === 'session' && 'clip' in c && take()
    take()
    api.storage.onChanged.addListener(on)
    const off = onChatBox(take)
    return () => {
      api.storage.onChanged.removeListener(on)
      off()
    }
  }, [])
  return waits
}

async function shoot(tab: Tab) {
  const url = await api.tabs.captureVisibleTab(tab.windowId, { format: 'png' })
  return new File([await (await fetch(url)).blob()], fileName(tab.title, 'png'), { type: 'image/png' })
}

/** Above the message box: the page beside the chat, and what to send of it. */
export function PageBar() {
  const tab = useTab()
  const [all, setAll] = useState(false)
  const [failed, setFailed] = useState(false)
  useEffect(() => void granted(ALL).then(setAll), [])
  useEffect(() => setFailed(false), [tab?.id, tab?.url])
  const site = pattern(tab?.url ?? '')
  if (!tab || !site) return null
  const attempt = (p: Promise<void>) => {
    setFailed(false)
    p.catch(() => setFailed(true))
  }
  const refuse = (ok: boolean) => ok || Promise.reject(new Error('refused'))

  const page = () =>
    attempt(
      api.permissions
        .request({ origins: [site] })
        .then(refuse)
        .then(() => pageText(tab.id, tab.url))
        .then((text) => put({ kind: 'page', title: tab.title, url: tab.url, text })),
    )
  const withAll = () =>
    api.permissions
      .request({ origins: [ALL] })
      .then(refuse)
      .then(() => (setAll(true), shoot(tab)))
  const screenshot = () =>
    attempt(
      // The toolbar button lets Chrome picture that tab without asking for all sites. Firefox only takes the request right after the click.
      (all ? shoot(tab) : isFirefox ? withAll() : shoot(tab).catch(withAll)).then((f) => chatBox()?.addFiles([f])),
    )

  const button = 'flex shrink-0 cursor-pointer items-center gap-1.5 rounded border border-line-strong px-2 py-1 text-[12px] text-fg-2 hover:text-fg'
  return (
    <div className="mb-2 px-0.5">
      <div className="flex items-center gap-2">
        <Globe size={14} className="shrink-0 text-fg-3" aria-hidden />
        <span className="min-w-0 flex-1 truncate text-[12.5px] text-fg-2">{tab.title}</span>
        <button type="button" className={button} title={t('ext.pageTitle')} onClick={page}>
          <FileText size={13} aria-hidden /> {t('ext.page')}
        </button>
        <button type="button" className={button} title={t('ext.screenshotTitle')} onClick={screenshot}>
          <Camera size={13} aria-hidden /> {t('ext.screenshot')}
        </button>
      </div>
      {failed && <p role="alert" className="mt-1.5 text-[12px] text-err">{t('ext.cannotRead')}</p>}
    </div>
  )
}
