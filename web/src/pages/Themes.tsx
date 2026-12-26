import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Plus } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { api, del, put, type ThemeInfo, type ThemeList } from '../api'
import { askConfirm } from '../components/dialogs'
import { Page } from '../components/Page'
import { Button, ErrorText, PageHeader, RowMenu, Tag, cx } from '../components/ui'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'
import { lookKey } from '../look/look'

const DARK = { bg: '#0a0a0a', surface: '#161616', line: '#262626', fg: '#fafafa', 'fg-3': '#8f8f8f' }

export const themesKey = (org: string) => ['themes', org]

/** A small drawing of the panel in a theme's colours. */
function Picture({ colors }: { colors: Record<string, string> }) {
  const c: Record<string, string> = { ...DARK, ...colors }
  const bar = (w: number, h: number, color: string) => <span className="block rounded-[2px]" style={{ width: w, height: h, background: color }} />
  return (
    <span aria-hidden className="flex h-[112px] w-full overflow-hidden" style={{ background: c.bg }}>
      <span className="flex w-14 flex-col gap-2 p-2.5" style={{ background: c.surface }}>
        {bar(32, 5, c.fg)}
        {bar(24, 4, c['fg-3'])}
        {bar(28, 4, c['fg-3'])}
        {bar(20, 4, c['fg-3'])}
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-3 p-3.5">
        {bar(80, 7, c.fg)}
        <span className="flex flex-col gap-2 rounded-[6px] border p-2.5" style={{ background: c.surface, borderColor: c.line }}>
          {bar(104, 4, c['fg-3'])}
          {bar(66, 4, c['fg-3'])}
        </span>
      </span>
    </span>
  )
}

function about(x: ThemeInfo) {
  if (x.kind === 'builtin') return tr('themes.about', x.name)
  if (x.description) return x.description
  const changes = [x.pages?.length && t('themes.nPages', { n: x.pages.length }), x.html && 'HTML'].filter(Boolean).join(' · ')
  return x.kind === 'plugin' ? [x.plugin, changes].filter(Boolean).join(' · ') : changes || t('themes.allPages')
}

/** Every theme to choose from. People pick their own; admins make themes and pick the one for everybody else. */
export default function Themes() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const nav = useNavigate()
  const q = useQuery({ queryKey: themesKey(org.id), queryFn: () => api<ThemeList>(`/api/orgs/${org.id}/themes`) })
  const refresh = () => Promise.all([qc.invalidateQueries({ queryKey: themesKey(org.id) }), qc.invalidateQueries({ queryKey: lookKey(org.id) })])
  const choose = useMutation({ mutationFn: (b: { theme?: string | null; org_theme?: string | null }) => put(`/api/orgs/${org.id}/look`, b), onSuccess: refresh })
  const remove = useMutation({ mutationFn: (x: ThemeInfo) => del(`/api/themes/${x.id.slice(4)}`), onSuccess: refresh })
  const list = q.data?.themes ?? []
  const has = (id: string | null | undefined) => (list.some((x) => x.id === id) ? id : null)
  const orgTheme = has(q.data?.org_theme) ?? 'builtin:dark'
  const chosen = has(q.data?.chosen)
  const shown = chosen ?? orgTheme

  const card = (x: ThemeInfo) => {
    const on = x.id === shown
    const name = x.kind === 'builtin' ? tr('themes.builtin', x.name) : x.name
    return (
      <li key={x.id} className={cx('relative overflow-hidden rounded-card border', on ? 'border-ink' : 'border-line hover:border-line-strong')}>
        <button type="button" aria-pressed={on} disabled={choose.isPending} onClick={() => choose.mutate({ theme: x.id })} className="block w-full cursor-pointer text-left focus-visible:outline-offset-[-2px]">
          <Picture colors={x.colors} />
          <span className="flex items-center gap-2.5 border-t border-line py-3 pr-11 pl-3.5">
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-2">
                <span className="truncate text-[14px] font-medium">{name}</span>
                {x.id === orgTheme && <Tag>{t('themes.orgDefault')}</Tag>}
              </span>
              <span className="mt-0.5 block truncate text-[12.5px] text-fg-3">{about(x)}</span>
            </span>
            {on && <Check size={16} aria-hidden className="shrink-0" />}
          </span>
        </button>
        {isAdmin && (
          <div className="absolute right-3 bottom-[19px]">
            <RowMenu
              label={name}
              width={230}
              items={[
                x.kind === 'own' && { label: t('common.edit'), onClick: () => nav(`/themes/${x.id.slice(4)}`) },
                x.id !== orgTheme && { label: t('themes.makeDefault'), onClick: () => choose.mutate({ org_theme: x.id }) },
                x.id === orgTheme && x.id !== 'builtin:dark' && { label: t('themes.clearDefault'), onClick: () => choose.mutate({ org_theme: null }) },
                x.kind === 'own' && {
                  label: t('common.delete'),
                  danger: true,
                  onClick: async () => (await askConfirm(t('themes.deleteConfirm', { name }), t('common.delete'))) && remove.mutate(x),
                },
              ]}
            />
          </div>
        )}
      </li>
    )
  }
  const group = (kind: ThemeInfo['kind'], title: string) => {
    const found = list.filter((x) => x.kind === kind)
    return (
      found.length > 0 && (
        <section aria-label={title}>
          <h2 className="mb-3 text-[15px] font-semibold">{title}</h2>
          <ul className="grid grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-4">{found.map(card)}</ul>
        </section>
      )
    )
  }
  return (
    <Page>
      <PageHeader
        title={t('nav.themes')}
        subtitle={t('themes.subtitle')}
        actions={
          <>
            {chosen && (
              <Button variant="ghost" disabled={choose.isPending} onClick={() => choose.mutate({ theme: null })}>
                {t('themes.useOrg')}
              </Button>
            )}
            {isAdmin && (
              <Button variant="primary" icon={<Plus size={16} />} onClick={() => nav('/themes/new')}>
                {t('themes.new')}
              </Button>
            )}
          </>
        }
      />
      <ErrorText error={q.error ?? choose.error ?? remove.error} />
      <div className="mt-6 flex flex-col gap-8">
        {group('own', t('themes.ofOrg', { org: org.name }))}
        {group('builtin', t('themes.builtIn'))}
        {group('plugin', t('themes.fromPlugins'))}
      </div>
      <p className="mt-8 text-[12.5px] leading-[1.5] text-fg-3">{t('themes.offHint', { address: `${location.origin}/?theme=off` })}</p>
    </Page>
  )
}
