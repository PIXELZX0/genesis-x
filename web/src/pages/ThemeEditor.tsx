import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Monitor, Smartphone } from 'lucide-react'
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { api, post, put, type LookFiles, type ServedLook } from '../api'
import { askConfirm } from '../components/dialogs'
import { useNavEntries } from '../components/nav'
import { Page } from '../components/Page'
import { Select } from '../components/Select'
import { Button, Empty, ErrorText, Field, Input, PageHeader, Segmented, Textarea, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { PREVIEW, lookKey, setDraft } from '../look/look'
import { themesKey } from './Themes'

interface Own {
  id: string
  name: string
  description: string
  files: LookFiles
}

/** What a new theme starts with: the panel's own colours, to change. */
const STARTER = `:root {
  color-scheme: dark; /* or light */
  --color-bg: #0a0a0a;
  --color-surface: #161616;
  --color-raised: #1c1c1c;
  --color-sunken: #0e0e0e;
  --color-line: #262626;
  --color-line-strong: #404040;
  --color-ink: #fafafa;
  --color-on-ink: #0a0a0a;
  --color-fg: #fafafa;
  --color-fg-2: #b4b4b4;
  --color-fg-3: #8f8f8f;
  --color-field: #6e6e6e;
  --radius-ui: 6px;
  --radius-card: 14px;
}
`
const ALL = '*'
/** Pages the navigation does not list. */
const INNER = ['/chat/*', '/agents/:id', '/computers/:id', '/skills/:id', '/artifacts/:id', '/settings/*', '/more']

/** Where the preview goes to show a page: the list, when the page is one of many. */
const address = (page: string) => (page === ALL ? '/' : page.replace(/\/(:|\*).*$/, '') || '/')

/** Writing a theme: CSS and HTML for the whole panel and for single pages, with the panel beside it. */
export default function ThemeEditor() {
  const { id } = useParams()
  const { isAdmin } = useOrg()
  const theme = useQuery({ queryKey: ['theme', id], queryFn: () => api<Own>(`/api/themes/${id}`), enabled: id !== 'new', refetchOnWindowFocus: false })
  if (!isAdmin)
    return (
      <Page>
        <Empty title={t('common.adminsOnly')}>{t('themes.adminsOnly')}</Empty>
      </Page>
    )
  if (id === 'new') return <Editor key="new" />
  if (theme.data) return <Editor key={id} own={theme.data} />
  return (
    <Page>
      {theme.isLoading && <p className="text-[13px] text-fg-3">{t('app.loading')}</p>}
      <ErrorText error={theme.error} />
    </Page>
  )
}

function Editor({ own }: { own?: Own }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const entries = useNavEntries()
  const [name, setName] = useState(own?.name ?? '')
  const [files, setFiles] = useState<LookFiles>(own?.files ?? { css: STARTER })
  const [page, setPage] = useState(ALL)
  const [kind, setKind] = useState<'css' | 'html'>('css')
  const [changed, setChanged] = useState(false)
  const [phone, setPhone] = useState(false)
  const [wrong, setWrong] = useState<unknown>(null)

  const labels = new Map([...entries.primary, ...entries.build, ...entries.workspace, ...entries.admin].map((e) => [e.to, e.label]))
  const known = [...labels.keys(), ...INNER].filter((p) => p !== '/themes')
  const pages = [...known, ...Object.keys(files.pages ?? {}).filter((p) => !known.includes(p))]
  const of = (p: string) => (p === ALL ? files : (files.pages?.[p] ?? {}))
  const now = of(page)
  const edit = (text: string) => {
    setChanged(true)
    setFiles((f) => (page === ALL ? { ...f, [kind]: text } : { ...f, pages: { ...f.pages, [page]: { ...f.pages?.[page], [kind]: text } } }))
  }

  // The server checks what is written, and the preview shows it once it is right.
  useEffect(() => {
    let old = false
    const wait = setTimeout(async () => {
      try {
        const look = await post<ServedLook>(`/api/orgs/${org.id}/themes/check`, files)
        if (old) return
        setDraft(look)
        setWrong(null)
      } catch (e) {
        if (!old) setWrong(e)
      }
    }, 350)
    return () => {
      old = true
      clearTimeout(wait)
    }
  }, [files, org.id])
  useEffect(() => () => setDraft(null), [])

  const save = useMutation({
    mutationFn: () => {
      const b = { name, description: own?.description ?? '', files }
      return own ? put(`/api/themes/${own.id}`, b) : post(`/api/orgs/${org.id}/themes`, b)
    },
    onSuccess: async () => {
      qc.removeQueries({ queryKey: ['theme', own?.id] })
      await Promise.all([qc.invalidateQueries({ queryKey: themesKey(org.id) }), qc.invalidateQueries({ queryKey: lookKey(org.id) })])
      nav('/themes')
    },
  })
  const leave = async () => (!changed || (await askConfirm(t('themes.leaveConfirm'), t('themes.leave')))) && nav('/themes')

  /** Tab indents; Escape first, then Tab, leaves the field. */
  const out = useRef(false)
  const tab = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Escape') out.current = true
    else if (e.key !== 'Tab' || e.shiftKey || out.current) out.current = false
    else {
      e.preventDefault()
      const at = e.currentTarget
      at.setRangeText('  ', at.selectionStart, at.selectionEnd, 'end')
      edit(at.value)
    }
  }

  return (
    <div className="flex h-full flex-col px-4 pt-5 pb-5 max-lg:overflow-y-auto md:px-8 md:pt-8">
      <PageHeader
        title={own ? own.name : t('themes.new')}
        crumbs={[{ label: t('nav.themes'), onClick: leave }, { label: own ? own.name : t('themes.new') }]}
        actions={
          <>
            <Button onClick={leave}>{t('common.cancel')}</Button>
            <Button variant="primary" disabled={!name.trim() || !!wrong || save.isPending} onClick={() => save.mutate()}>
              {t('common.save')}
            </Button>
          </>
        }
      />
      <div className="mt-5 grid min-h-0 flex-1 grid-cols-1 gap-5 lg:grid-cols-[minmax(320px,420px)_minmax(0,1fr)]">
        <div className="flex min-h-0 flex-col gap-4">
          <Field label={t('themes.name')}>
            <Input value={name} maxLength={80} onChange={(e) => (setName(e.target.value), setChanged(true))} />
          </Field>
          <Field label={t('themes.page')}>
            <Select
              value={page}
              onChange={setPage}
              options={[ALL, ...pages].map((p) => ({ value: p, label: `${p === ALL ? t('themes.allPages') : labels.has(p) ? `${labels.get(p)} · ${p}` : p}${of(p).css || of(p).html ? ' •' : ''}` }))}
            />
          </Field>
          <Segmented
            className="self-start"
            label={t('themes.file')}
            value={kind}
            onChange={setKind}
            options={[
              { id: 'css', label: 'CSS' },
              { id: 'html', label: 'HTML' },
            ]}
          />
          <Textarea
            aria-label={`${page === ALL ? t('themes.allPages') : page} ${kind.toUpperCase()}`}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            wrap="off"
            value={now[kind] ?? ''}
            placeholder={kind === 'css' ? "[data-gx='panel'] {\n  border-radius: 16px;\n}" : page === ALL ? '<gx-sidebar></gx-sidebar>\n<gx-page></gx-page>\n<gx-tabbar></gx-tabbar>' : '<header>…</header>\n<gx-page></gx-page>'}
            onChange={(e) => edit(e.target.value)}
            onKeyDown={tab}
            className="min-h-[260px] w-full flex-1 resize-none py-2.5 font-mono !text-[12.5px] leading-[1.6]"
          />
          <ErrorText error={wrong ?? save.error} />
          <p className="text-[12.5px] leading-[1.5] text-fg-3">{t(kind === 'css' ? 'themes.cssHint' : page === ALL ? 'themes.htmlAllHint' : 'themes.htmlPageHint')}</p>
        </div>
        <Preview path={address(page)} phone={phone} onPhone={setPhone} />
      </div>
    </div>
  )
}

/** The panel itself in a frame, as wide as a desktop's or a phone's window and drawn smaller to fit. */
function Preview({ path, phone, onPhone }: { path: string; phone: boolean; onPhone: (p: boolean) => void }) {
  const box = useRef<HTMLDivElement>(null)
  const [size, setSize] = useState({ w: 0, h: 0 })
  useLayoutEffect(() => {
    const el = box.current!
    const seen = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }))
    seen.observe(el)
    return () => seen.disconnect()
  }, [])
  const width = phone ? 390 : Math.max(1200, size.w)
  const scale = Math.min(1, size.w / width)
  return (
    <section aria-label={t('themes.preview')} className="flex min-h-[420px] flex-col overflow-hidden rounded-ui border border-line-strong">
      <div className="flex h-10 shrink-0 items-center gap-1 border-b border-line bg-surface px-3">
        <span className="min-w-0 flex-1 truncate font-mono text-[12px] text-fg-2">{path}</span>
        {([false, true] as const).map((p) => (
          <button key={String(p)} type="button" aria-pressed={phone === p} aria-label={t(p ? 'themes.phone' : 'themes.desktop')} title={t(p ? 'themes.phone' : 'themes.desktop')} onClick={() => onPhone(p)} className={cx('hit cursor-pointer rounded-[4px] p-1.5', phone === p ? 'bg-line text-fg' : 'text-fg-3 hover:text-fg')}>
            {p ? <Smartphone size={14} /> : <Monitor size={14} />}
          </button>
        ))}
      </div>
      <div ref={box} className="relative min-h-0 flex-1 overflow-hidden bg-canvas">
        {size.w > 0 && (
          <iframe name={PREVIEW} key={path} src={path} title={t('themes.preview')} className="absolute top-0 border-0" style={{ width, height: size.h / scale, transform: `scale(${scale})`, transformOrigin: '0 0', left: (size.w - width * scale) / 2 }} />
        )}
      </div>
    </section>
  )
}
