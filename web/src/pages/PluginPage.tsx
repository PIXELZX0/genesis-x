import { Puzzle } from 'lucide-react'
import { useParams } from 'react-router-dom'
import { usePageTitle } from '../components/a11y'
import { Page } from '../components/Page'
import { Empty } from '../components/ui'
import { t } from '../i18n'
import { useLook } from '../look/look'
import { PluginFrame } from '../look/PluginFrame'

/** A page a plugin added. */
export default function PluginPage() {
  const { plugin, name, '*': rest = '' } = useParams()
  const page = useLook().pages.find((p) => p.plugin === plugin && p.name === name)
  usePageTitle(page?.title)
  if (!page)
    return (
      <Page>
        <Empty icon={<Puzzle size={26} />} title={t('pluginPage.gone')}>
          {t('pluginPage.goneBody', { plugin: plugin ?? '' })}
        </Empty>
      </Page>
    )
  return <PluginFrame key={page.src} page={page} path={rest} className="block h-full w-full border-0" />
}
