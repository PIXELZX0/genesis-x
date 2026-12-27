/** The small window that asks about a site while the side panel is closed. */
import { useEffect, useRef } from 'react'
import { createRoot } from 'react-dom/client'
import './style.css'
import { I18nProvider } from '../../src/i18n'
import { AskCard } from './AskCard'
import { useBackground } from './hooks'

function Asks() {
  const { asks } = useBackground('ask')
  const had = useRef(false)
  useEffect(() => {
    if (asks.length) had.current = true
    else if (had.current) window.close()
  }, [asks])
  return <main className="flex flex-col gap-3 p-4">{asks.map((a) => <AskCard key={a.id} ask={a} />)}</main>
}

createRoot(document.getElementById('root')!).render(
  <I18nProvider>
    <Asks />
  </I18nProvider>,
)
