import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Atom, Check, ChevronLeft, ChevronRight, CodeXml, Copy, Download, FileCode, FileText, Globe, Image as ImageIcon, Info, Link2, Lock, PanelRightOpen, RotateCcw, Share, Users, Workflow, X } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, put, type ArtifactDetail, type ArtifactInfo, type ArtifactKind, type ArtifactShare, type ArtifactVersion } from '../api'
import { useOrg } from '../ctx'
import { clock } from '../format'
import { t, tr } from '../i18n'
import { Button, ErrorText, Modal, Segmented, copyText, cx } from './ui'

export const ARTIFACT_KINDS: ArtifactKind[] = ['html', 'react', 'markdown', 'mermaid', 'svg', 'code']

export function kindIcon(kind: string, size = 15) {
  switch (kind) {
    case 'html':
      return <CodeXml size={size} />
    case 'react':
      return <Atom size={size} />
    case 'markdown':
      return <FileText size={size} />
    case 'mermaid':
      return <Workflow size={size} />
    case 'svg':
      return <ImageIcon size={size} />
    default:
      return <FileCode size={size} />
  }
}

/** HTML, Markdown, …; for code, its language. */
export function kindLabel(kind: string, language?: string | null) {
  if (kind === 'code' && language) return language.charAt(0).toUpperCase() + language.slice(1)
  return tr('artifact.kind', kind)
}

const SANDBOX = 'allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-modals allow-downloads'

/** The rendered document. It runs in a sandbox with an opaque origin, so it cannot reach the panel or the API. */
export function ArtifactFrame({ src, title, className }: { src: string; title: string; className?: string }) {
  return <iframe key={src} src={src} title={title} sandbox={SANDBOX} referrerPolicy="no-referrer" className={cx('h-full w-full border-0 bg-white', className)} />
}

const SHARE_ICON: Record<ArtifactShare, ReactNode> = {
  private: <Lock size={12} />,
  org: <Users size={12} />,
  public: <Globe size={12} />,
}

export function ShareLabel({ share, org }: { share: ArtifactShare; org: string }) {
  return (
    <span className="flex items-center gap-1.5 text-[11.5px] text-fg-2">
      {SHARE_ICON[share]}
      {share === 'org' ? t('artifact.share.org', { org }) : t(`artifact.share.${share}`)}
    </span>
  )
}

/** Shows one artifact: its header (title, versions, preview or code, copy, download, share) and the document. */
export function ArtifactView({ id, version, onVersion, onClose, className }: { id: string; version?: number | null; onVersion: (v: number | null) => void; onClose?: () => void; className?: string }) {
  const a = useQuery({ queryKey: ['artifact', id], queryFn: () => api<ArtifactDetail>(`/api/artifacts/${id}`) })
  const [tab, setTab] = useState<'preview' | 'code'>('preview')
  const [menu, setMenu] = useState(false)
  const [sharing, setSharing] = useState(false)
  const [copied, setCopied] = useState(false)
  const d = a.data
  const latest = d?.version ?? 0
  const v = version && d && version <= latest ? version : latest
  const shown = d?.versions.find((x) => x.version === v)
  const src = useQuery({ queryKey: ['artifact-version', id, v], queryFn: () => api<ArtifactVersion>(`/api/artifacts/${id}/versions/${v}`), enabled: !!d && v > 0 })
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!menu) return
    const close = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setMenu(false)
    document.addEventListener('mousedown', close)
    return () => document.removeEventListener('mousedown', close)
  }, [menu])
  const go = (n: number) => onVersion(n >= latest ? null : n)
  const copy = async () => {
    const text = src.data?.content ?? (await api<ArtifactVersion>(`/api/artifacts/${id}/versions/${v}`)).content
    if (await copyText(text)) {
      setCopied(true)
      setTimeout(() => setCopied(false), 1500)
    }
  }
  const icon = 'flex size-[30px] pointer-coarse:size-10 shrink-0 cursor-pointer items-center justify-center rounded-ui text-fg-2 hover:bg-surface hover:text-fg disabled:opacity-40'
  if (a.error) {
    return (
      <div className={cx('flex flex-col', className)}>
        <div className="flex h-[60px] items-center justify-end border-b border-line px-4">{onClose && <button type="button" aria-label={t('common.close')} className={icon} onClick={onClose}><X size={16} aria-hidden /></button>}</div>
        <div className="p-6">
          <ErrorText error={a.error} />
        </div>
      </div>
    )
  }
  return (
    <div className={cx('flex min-w-0 flex-col', className)} data-testid="artifact-view">
      <div className="relative flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-4 py-2 md:h-[60px] md:flex-nowrap md:py-0">
        <div className="min-w-0 flex-1 max-md:basis-3/5">
          <h2 className="truncate text-[14px] font-semibold">{shown?.title ?? d?.title ?? ''}</h2>
          <p className="truncate font-mono text-[11px] text-fg-3">{d ? `${kindLabel(d.kind, d.language)} · ${clock(shown?.created_at ?? d.updated_at)}` : ' '}</p>
        </div>
        {/* On a phone the controls get a line of their own under the title. */}
        <div className="flex items-center gap-2 max-md:order-last max-md:basis-full max-md:justify-between">
        {d && (
          <div ref={box} className="relative">
            <div className={cx('flex h-[30px] items-center gap-1 rounded-ui border px-1 pointer-coarse:h-10 pointer-coarse:gap-3 pointer-coarse:px-2.5', menu ? 'border-fg-2' : 'border-line-strong')}>
              <button className="hit cursor-pointer text-fg-2 hover:text-fg disabled:opacity-30" disabled={v <= 1} onClick={() => go(v - 1)} aria-label={t('artifact.previous')}>
                <ChevronLeft size={14} />
              </button>
              <button className="cursor-pointer px-1 font-mono text-[12px]" onClick={() => setMenu(!menu)} title={t('artifact.versions')} data-testid="artifact-version">
                v{v}
              </button>
              <button className="hit cursor-pointer text-fg-2 hover:text-fg disabled:opacity-30" disabled={v >= latest} onClick={() => go(v + 1)} aria-label={t('artifact.next')}>
                <ChevronRight size={14} />
              </button>
            </div>
            {menu && (
              <div className="absolute top-[46px] right-0 z-30 w-[300px] max-md:right-auto max-md:left-0 rounded-ui border border-line-strong bg-surface p-1 shadow-xl">
                <p className="label-caps px-2.5 pt-1.5 pb-1 !text-[10.5px]">{t('artifact.versions')}</p>
                <div className="max-h-[320px] overflow-y-auto">
                  {[...d.versions].reverse().map((x) => (
                    <button key={x.version} onClick={() => (go(x.version), setMenu(false))} className={cx('flex w-full cursor-pointer items-center gap-2.5 rounded-[4px] px-2.5 py-1.5 text-left', x.version === v ? 'bg-raised' : 'hover:bg-raised')}>
                      <span className="w-[26px] font-mono text-[12px]">v{x.version}</span>
                      <span className={cx('min-w-0 flex-1 truncate text-[12.5px]', x.version === v ? 'text-fg' : 'text-fg-2')}>
                        {tr('artifact.action', x.action)}
                        {x.title !== d.title ? ` · ${x.title}` : ''}
                      </span>
                      <span className="font-mono text-[11px] text-fg-3">{clock(x.created_at)}</span>
                      {x.version === v ? <Check size={13} /> : <span className="w-[13px]" />}
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}
        <Segmented value={tab} onChange={setTab} label={t('artifact.view')} options={[{ id: 'preview', label: t('artifact.preview') }, { id: 'code', label: t('artifact.code') }]} />
        <button className={icon} onClick={copy} disabled={!d} title={copied ? t('common.copied') : t('artifact.copy')} aria-label={t('artifact.copy')}>
          {copied ? <Check size={15} /> : <Copy size={15} />}
        </button>
        <a className={icon} href={`/api/artifacts/${id}/download?v=${v}`} title={t('chat.download')} aria-label={t('chat.download')}>
          <Download size={15} />
        </a>
        {d?.can_manage && (
          <Button size="sm" variant="primary" icon={<Share size={13} />} onClick={() => setSharing(true)} data-testid="artifact-share">
            {t('artifact.shareButton')}
          </Button>
        )}
        </div>
        {onClose && (
          <button className={icon} onClick={onClose} title={t('common.close')} aria-label={t('common.close')}>
            <X size={16} />
          </button>
        )}
      </div>
      <div className="min-h-0 flex-1">
        {!d || v === 0 ? null : tab === 'preview' ? (
          <ArtifactFrame src={`/api/artifacts/${id}/document?v=${v}`} title={shown?.title ?? d.title} />
        ) : (
          <CodeView text={src.data?.content} />
        )}
      </div>
      {sharing && d && <ShareDialog artifact={d} onClose={() => setSharing(false)} />}
    </div>
  )
}

function CodeView({ text }: { text?: string }) {
  if (text === undefined) return <div className="h-full bg-[#0e0e0e]" />
  const lines = text.split('\n')
  return (
    <div tabIndex={0} role="group" aria-label={t('artifact.code')} className="h-full overflow-auto bg-[#0e0e0e] py-3.5 font-mono text-[12px] leading-[19px]">
      <table className="border-collapse">
        <tbody>
          {lines.map((l, i) => (
            <tr key={i}>
              <td className="w-[1%] pr-3.5 pl-3 text-right align-top whitespace-nowrap text-fg-3 select-none">{i + 1}</td>
              <td className="pr-4 whitespace-pre text-fg-2">{l || ' '}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** Who may open an artifact, and its public link. */
export function ShareDialog({ artifact, onClose }: { artifact: ArtifactDetail; onClose: () => void }) {
  const qc = useQueryClient()
  const { org } = useOrg()
  const [copied, setCopied] = useState(false)
  const set = useMutation({
    mutationFn: (b: { share: ArtifactShare; reset_link?: boolean }) => put<{ share: ArtifactShare; share_url: string | null }>(`/api/artifacts/${artifact.id}/share`, b),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['artifact', artifact.id] })
      qc.invalidateQueries({ queryKey: ['artifacts'] })
      qc.invalidateQueries({ queryKey: ['session-artifacts'] })
    },
  })
  const share = set.isPending && set.variables ? set.variables.share : artifact.share
  const url = artifact.share_url
  const option = (id: ArtifactShare, icon: ReactNode, title: string, sub: string) => (
    <button
      key={id}
      type="button"
      onClick={() => id !== artifact.share && set.mutate({ share: id })}
      data-testid={`share-${id}`}
      className={cx('flex w-full cursor-pointer items-center gap-3 rounded-ui border px-3 py-2.5 text-left', share === id ? 'border-ink' : 'border-line hover:border-line-strong')}
    >
      <span className={cx('flex size-4 shrink-0 items-center justify-center rounded-full border', share === id ? 'border-ink' : 'border-line-strong')}>{share === id && <span className="size-2 rounded-full bg-ink" />}</span>
      <span className={cx('flex size-8 shrink-0 items-center justify-center rounded-ui bg-raised', share === id ? 'text-fg' : 'text-fg-2')}>{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block text-[13.5px] font-medium">{title}</span>
        <span className="block text-[12px] text-fg-3">{sub}</span>
      </span>
    </button>
  )
  return (
    <Modal title={t('artifact.shareTitle', { title: artifact.title })} subtitle={t('artifact.shareSub')} onClose={onClose} width={540} footer={<Button variant="primary" onClick={onClose}>{t('common.done')}</Button>}>
      <div className="flex flex-col gap-2">
        {option('private', <Lock size={15} />, t('artifact.share.private'), t('artifact.share.privateSub'))}
        {option('org', <Users size={15} />, t('artifact.share.org', { org: org.name }), t('artifact.share.orgSub'))}
        {option('public', <Globe size={15} />, t('artifact.share.public'), t('artifact.share.publicSub'))}
      </div>
      {artifact.share === 'public' && url && (
        <div className="flex flex-col gap-1.5">
          <span className="text-[12px] text-fg-2">{t('artifact.publicLink')}</span>
          <div className="flex items-center gap-2">
            <div className="flex h-[34px] min-w-0 flex-1 items-center gap-2 rounded-ui border border-line-strong px-3">
              <Link2 size={14} className="shrink-0 text-fg-3" />
              <a href={url} target="_blank" rel="noreferrer" className="truncate font-mono text-[12.5px] hover:underline" data-testid="share-url">
                {url}
              </a>
            </div>
            <Button icon={copied ? <Check size={14} /> : <Copy size={14} />} onClick={() => copyText(url).then((ok) => ok && (setCopied(true), setTimeout(() => setCopied(false), 1500)))}>
              {copied ? t('common.copied') : t('artifact.copyLink')}
            </Button>
          </div>
          <div className="flex items-center gap-1.5 text-[12px]">
            <RotateCcw size={12} className="text-fg-3" />
            <button type="button" className="hit cursor-pointer text-fg-2 hover:text-fg" disabled={set.isPending} onClick={() => set.mutate({ share: 'public', reset_link: true })}>
              {t('artifact.resetLink')}
            </button>
            <span className="text-fg-3">· {t('artifact.resetLinkHint')}</span>
          </div>
        </div>
      )}
      <div className="flex items-start gap-2 text-[12px] leading-snug text-fg-3">
        <Info size={14} className="mt-px shrink-0" />
        {t('artifact.shareNote')}
      </div>
      <ErrorText error={set.error} />
    </Modal>
  )
}

/** An artifact call in the chat: what it made, to open beside the conversation. */
export function ArtifactCard({ title, kind, language, version, running, selected, onOpen }: { title: string; kind: string; language?: string | null; version?: number; running: boolean; selected: boolean; onOpen?: () => void }) {
  return (
    <button
      type="button"
      disabled={!onOpen}
      onClick={onOpen}
      data-testid="artifact-card"
      className={cx('flex w-full max-w-[420px] cursor-pointer items-center gap-3 rounded-ui border px-3 py-2.5 text-left transition-colors disabled:cursor-default', selected ? 'border-ink' : 'border-line-strong hover:border-fg-3')}
    >
      <span className="flex size-[38px] shrink-0 items-center justify-center rounded-ui border border-line bg-surface text-fg">{kindIcon(kind, 16)}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[13.5px] font-medium">{title || t('common.untitled')}</span>
        <span className={cx('block truncate font-mono text-[11px] text-fg-3', running && 'animate-pulse')}>{running ? t('artifact.writing') : [kindLabel(kind, language), version ? `v${version}` : ''].filter(Boolean).join(' · ')}</span>
      </span>
      {onOpen && (
        <span className="flex shrink-0 items-center gap-1.5 text-[12.5px] text-fg-2">
          {t('artifact.open')} <PanelRightOpen size={14} />
        </span>
      )}
    </button>
  )
}

export type { ArtifactInfo }
