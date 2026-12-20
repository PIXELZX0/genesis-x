import type { ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { Page } from '../components/Page'
import { PageHeader, Tabs } from '../components/ui'
import { t } from '../i18n'

export type SettingsTab = 'email' | 'files' | 'signup' | 'updates'

/** System-wide settings (system administrators): one tab per area, each its own route. */
export function SettingsShell({ tab, actions, children }: { tab: SettingsTab; actions?: ReactNode; children: ReactNode }) {
  const nav = useNavigate()
  return (
    <Page>
      <PageHeader title={t('nav.settings')} subtitle={t('settings.subtitle')} actions={actions} />
      <div className="mt-5">
        <Tabs
          tabs={[
            { id: 'email', label: t('settings.email') },
            { id: 'files', label: t('settings.files') },
            { id: 'signup', label: t('settings.signup') },
            { id: 'updates', label: t('settings.updates') },
          ]}
          value={tab}
          onChange={(id) => nav(`/settings/${id}`)}
        />
      </div>
      {children}
    </Page>
  )
}
