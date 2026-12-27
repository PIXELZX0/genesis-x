import { MousePointerClick } from 'lucide-react'
import { useState } from 'react'
import { Button } from '../../src/components/ui'
import { t } from '../../src/i18n'
import { api, type Answer, type Ask, type ToBackground } from './env'

/** An agent asks to use a site. Allowing it also has the browser ask, unless it already did. */
export function AskCard({ ask, onDone }: { ask: Ask; onDone?: () => void }) {
  const [refused, setRefused] = useState(false)
  const say = (answer: Answer) => api.runtime.sendMessage({ type: 'answer', id: ask.id, answer } satisfies ToBackground).then(onDone)
  // The request has to be the first thing a click does.
  const allow = (answer: Answer) => api.permissions.request({ origins: [ask.pattern] }).then((ok) => (ok ? void say(answer) : setRefused(true)))
  return (
    <section role="alertdialog" aria-label={t('ext.asks', { agent: ask.agent })} className="flex flex-col gap-2.5 rounded-ui border border-warn bg-bg p-3.5">
      <h2 className="flex items-start gap-2 text-[13px] font-semibold">
        <MousePointerClick size={15} className="mt-0.5 shrink-0 text-warn" aria-hidden />
        {t('ext.asks', { agent: ask.agent })}
      </h2>
      <p className="font-mono text-[13px] break-all">{ask.host}</p>
      <p className="text-[12.5px] leading-relaxed text-fg-2">{refused ? t('ext.cannotRead') : t('ext.asksSub')}</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" className="mr-auto" onClick={() => say('never')}>
          {t('ext.deny')}
        </Button>
        <Button size="sm" onClick={() => allow('once')}>
          {t('ext.once')}
        </Button>
        <Button size="sm" variant="primary" onClick={() => allow('always')}>
          {t('ext.always')}
        </Button>
      </div>
    </section>
  )
}
