import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link2, Mail, ShieldCheck, UserPlus } from 'lucide-react'
import { useEffect, useState, type ReactNode } from 'react'
import { api, put, type SignupSettings } from '../api'
import { Page } from '../components/Page'
import { Button, Empty, ErrorText, Panel, cx } from '../components/ui'
import { SettingsShell } from './Settings'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t } from '../i18n'

/** Who may create an account on this server (system administrators). */
export default function SystemSignup() {
  const { me } = useOrg()
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['signup-settings'], queryFn: () => api<SignupSettings>('/api/system/signup') })
  const [open, setOpen] = useState<boolean | null>(null)
  useEffect(() => {
    if (q.data) setOpen(q.data.allow_signup)
  }, [q.data])
  const save = useMutation({
    mutationFn: () => put<SignupSettings>('/api/system/signup', { allow_signup: open }),
    onSuccess: (d) => {
      qc.setQueryData(['signup-settings'], d)
      qc.invalidateQueries({ queryKey: ['auth-options'] })
    },
  })
  if (!me.is_superadmin) return <Page><Empty title={t('common.adminsOnly')}>{t('signup.adminsOnly')}</Empty></Page>
  const d = q.data
  return (
    <SettingsShell tab="signup">
      <ErrorText error={q.error ?? save.error} />
      {d && open !== null && (
        <div className="mt-5 grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_380px]">
          <Panel
            title={t('signup.who')}
            action={d.updated_at && <span className="font-mono text-[11px] text-fg-3">{t('signup.updated', { ago: ago(d.updated_at), by: d.updated_by ?? '—' })}</span>}
          >
            <form
              className="flex flex-col gap-3 p-4"
              onSubmit={(e) => {
                e.preventDefault()
                save.mutate()
              }}
            >
              <Choice on={!open} title={t('signup.invited')} body={t('signup.invitedBody')} onClick={() => setOpen(false)} />
              <Choice on={open} title={t('signup.anyone')} body={t('signup.anyoneBody')} onClick={() => setOpen(true)} />
              <div className="flex items-center gap-3 pt-1">
                <span className="min-w-0 flex-1 font-mono text-[11.5px] text-fg-3">
                  {d.set ? t('signup.envNote') : t('signup.envDefault', { value: d.default ? 'true' : 'false' })}
                </span>
                <Button type="submit" variant="primary" disabled={open === d.allow_signup || save.isPending}>
                  {t('common.save')}
                </Button>
              </div>
            </form>
            <div className="flex items-center gap-2.5 border-t border-line px-4 py-3 text-[12.5px] text-fg-2">
              <span className={cx('size-1.5 shrink-0 rounded-full', d.allow_signup ? 'bg-ok' : 'bg-warn')} />
              {d.allow_signup
                ? t('signup.statusOpen')
                : d.pending_invites > 0
                  ? t('signup.statusClosed', { n: d.pending_invites, orgs: d.invite_orgs })
                  : t('signup.statusClosedNone')}
            </div>
          </Panel>
          <Panel title={t('signup.inviting')}>
            <Info icon={<UserPlus size={15} />} title={t('signup.addMember')} body={t('signup.addMemberBody')} />
            <Info icon={<Mail size={15} />} title={t('signup.byEmail')} body={t('signup.byEmailBody')} />
            <Info icon={<Link2 size={15} />} title={t('signup.copyLink')} body={t('signup.copyLinkBody')} />
            <Info icon={<ShieldCheck size={15} />} title={t('signup.first')} body={t('signup.firstBody')} last />
          </Panel>
        </div>
      )}
    </SettingsShell>
  )
}

function Choice({ on, title, body, onClick }: { on: boolean; title: string; body: string; onClick: () => void }) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={on}
      onClick={onClick}
      className={cx(
        'flex cursor-pointer gap-3 rounded-ui border p-3 text-left',
        on ? 'border-line-strong bg-sunken' : 'border-line hover:border-line-strong',
      )}
    >
      <span className={cx('mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border', on ? 'border-ink' : 'border-line-strong')}>
        {on && <span className="size-1.5 rounded-full bg-ink" />}
      </span>
      <span className="flex min-w-0 flex-col gap-1">
        <span className="text-[13.5px] font-medium text-fg">{title}</span>
        <span className="text-[12.5px] leading-relaxed text-fg-3">{body}</span>
      </span>
    </button>
  )
}

function Info({ icon, title, body, last }: { icon: ReactNode; title: string; body: string; last?: boolean }) {
  return (
    <div className={cx('flex gap-3 px-4 py-3', !last && 'border-b border-line')}>
      <span className="mt-0.5 shrink-0 text-fg-2">{icon}</span>
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="text-[13px] font-medium text-fg">{title}</span>
        <span className="text-[12px] leading-relaxed text-fg-3">{body}</span>
      </div>
    </div>
  )
}
