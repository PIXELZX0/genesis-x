import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { api, put, type FileLimits } from '../api'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, Field, Input, Panel } from '../components/ui'
import { SettingsShell } from './Settings'
import { useOrg } from '../ctx'
import { t } from '../i18n'

/** The limits every chat's files keep to, with the default the server uses when unset. */
export function useFileLimits() {
  return useQuery({ queryKey: ['file-limits'], queryFn: () => api<FileLimits>('/api/system/files'), staleTime: 300_000 })
}

/** How large a file people and agents may send in a chat (system administrators). */
export default function SystemFiles() {
  const { me } = useOrg()
  const qc = useQueryClient()
  const q = useFileLimits()
  const [mb, setMb] = useState('')
  useEffect(() => {
    if (q.data) setMb(String(q.data.max_attachment_mb))
  }, [q.data])
  const save = useMutation({
    mutationFn: () => put<FileLimits>('/api/system/files', { max_attachment_mb: Number(mb) }),
    onSuccess: (d) => qc.setQueryData(['file-limits'], d),
  })
  if (!me.is_superadmin) return <Page><Empty title={t('common.adminsOnly')}>{t('files.adminsOnly')}</Empty></Page>
  const d = q.data
  const n = Number(mb)
  const valid = Number.isInteger(n) && n >= 1 && (!d || n <= d.limit_mb)
  return (
    <SettingsShell tab="files">
      <p className="mt-4 text-[13px] text-fg-2">{t('files.subtitle')}</p>
      <ErrorText error={q.error ?? save.error} />
      {d && (
        <Panel title={t('files.attachments')} className="mt-4">
          <form
            className="flex flex-col gap-4 p-4"
            onSubmit={(e) => {
              e.preventDefault()
              if (valid) save.mutate()
            }}
          >
            <Field label={t('files.maxSize')} hint={t('files.maxSizeHint', { def: d.default_mb, limit: d.limit_mb })}>
              <div className="flex max-w-[220px] items-center gap-2">
                <Input type="number" min={1} max={d.limit_mb} step={1} value={mb} onChange={(e) => setMb(e.target.value)} mono />
                <span className="text-[13px] text-fg-2">MB</span>
              </div>
            </Field>
            <div className="flex items-center gap-3">
              <Button type="submit" variant="primary" disabled={!valid || n === d.max_attachment_mb || save.isPending}>
                {t('common.save')}
              </Button>
              {n !== d.default_mb && (
                <Button type="button" variant="ghost" onClick={() => setMb(String(d.default_mb))}>
                  {t('files.useDefault', { def: d.default_mb })}
                </Button>
              )}
            </div>
          </form>
        </Panel>
      )}
    </SettingsShell>
  )
}
