import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRound, Link2, Send, Trash2, UserPlus } from 'lucide-react'
import { useEffect, useState, type ReactNode } from 'react'
import { api, del, post, put, type MailTest, type SystemEmail as Settings } from '../api'
import { Page } from '../components/Page'
import { SmtpFields, smtpBody, smtpForm, smtpReady, testText, type SmtpForm } from '../components/SmtpFields'
import { askConfirm } from '../components/dialogs'
import { Button, Dot, Empty, ErrorText, Panel } from '../components/ui'
import { SettingsShell } from './Settings'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t } from '../i18n'

/** The mail server the control plane sends password resets and invitations through. */
export default function SystemEmail() {
  const { me } = useOrg()
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['system-email'], queryFn: () => api<Settings>('/api/system/email'), enabled: me.is_superadmin })
  const [f, setF] = useState<SmtpForm | null>(null)
  const [result, setResult] = useState<MailTest | null>(null)
  useEffect(() => {
    if (q.data && !f) setF(smtpForm(q.data.configured ? q.data : null))
  }, [q.data, f])
  const save = useMutation({
    mutationFn: () => put<Settings>('/api/system/email', smtpBody(f!)),
    onSuccess: (d) => {
      qc.setQueryData(['system-email'], d)
      setF(smtpForm(d.configured ? d : null))
    },
  })
  const remove = useMutation({
    mutationFn: () => del('/api/system/email'),
    onSuccess: () => {
      setF(null)
      setResult(null)
      qc.invalidateQueries({ queryKey: ['system-email'] })
    },
  })
  const test = useMutation({
    mutationFn: () => post<MailTest>('/api/system/email/test'),
    onMutate: () => setResult(null),
    onSuccess: setResult,
    onError: (e) => setResult({ ok: false, error: (e as Error).message }),
  })

  if (!me.is_superadmin) return <Page><Empty title={t('common.adminsOnly')}>{t('sysmail.adminsOnly')}</Empty></Page>
  const d = q.data

  return (
    <SettingsShell
      tab="email"
      actions={
        <Button icon={<Send size={15} />} disabled={!d?.configured || test.isPending} onClick={() => test.mutate()}>
          {test.isPending ? t('sysmail.sending') : t('sysmail.test')}
        </Button>
      }
    >
      <p className="mt-4 text-[13px] text-fg-2">{t('sysmail.subtitle')}</p>
      <ErrorText error={q.error} />
      {d && f && (
        <div className="mt-4 grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
          <Panel
            title={t('sysmail.server')}
            action={<span className="font-mono text-[11px] text-fg-3">{d.configured ? t('sysmail.updated', { ago: ago(d.updated_at) }) : t('sysmail.notSet')}</span>}
          >
            <form
              className="flex flex-col gap-4 p-4"
              onSubmit={(e) => {
                e.preventDefault()
                save.mutate()
              }}
            >
              <SmtpFields f={f} set={setF} hasPassword={d.configured && d.has_password} />
              <ErrorText error={save.error ?? remove.error} />
              <div className="flex items-center justify-between">
                {d.configured ? (
                  <Button type="button" variant="ghost" className="!text-err" icon={<Trash2 size={14} />} onClick={async () => (await askConfirm(t('sysmail.removeConfirm'), t('sysmail.remove'))) && remove.mutate()}>
                    {t('sysmail.remove')}
                  </Button>
                ) : (
                  <span />
                )}
                <Button type="submit" variant="primary" disabled={!smtpReady(f) || save.isPending}>
                  {t('common.save')}
                </Button>
              </div>
            </form>
            {(result || (save.isSuccess && !save.isPending)) && (
              <div className="flex items-center gap-2 border-t border-line px-4 py-3 text-[12.5px] text-fg-2">
                {result ? (
                  <>
                    <Dot status={result.ok ? 'online' : 'error'} />
                    <span className={result.ok ? '' : 'text-err'}>{testText(result)}</span>
                  </>
                ) : (
                  <span className="text-ok">{t('sysmail.saved')}</span>
                )}
              </div>
            )}
          </Panel>
          <Panel title={t('sysmail.sentFor')}>
            <Use icon={<KeyRound size={16} />} title={t('sysmail.resets')}>
              {t('sysmail.resetsBody')}
            </Use>
            <Use icon={<UserPlus size={16} />} title={t('sysmail.invites')}>
              {t('sysmail.invitesBody')}
            </Use>
            <Use icon={<Link2 size={16} />} title={t('sysmail.links')}>
              <span className="block font-mono text-[12px] text-fg-2">{d.public_url}</span>
              {t('sysmail.linksBody')}
            </Use>
          </Panel>
        </div>
      )}
    </SettingsShell>
  )
}

function Use({ icon, title, children }: { icon: ReactNode; title: string; children: ReactNode }) {
  return (
    <div className="flex gap-3 border-b border-line px-4 py-3 last:border-b-0">
      <span className="mt-0.5 text-fg-2">{icon}</span>
      <div className="min-w-0">
        <p className="text-[14px] font-medium">{title}</p>
        <p className="mt-0.5 text-[12.5px] leading-relaxed text-fg-3">{children}</p>
      </div>
    </div>
  )
}
