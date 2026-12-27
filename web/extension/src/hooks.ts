import { useEffect, useState } from 'react'
import { api, load, type Saved, type State } from './env'

/** The extension's settings, as they change. */
export function useSaved(): Saved | null {
  const [s, set] = useState<Saved | null>(null)
  useEffect(() => {
    const read = () => void load().then(set)
    read()
    const on = (_: unknown, area: string) => area === 'local' && read()
    api.storage.onChanged.addListener(on)
    return () => api.storage.onChanged.removeListener(on)
  }, [])
  return s
}

/** What the background page is doing. `name` is `panel` for the side panel. */
export function useBackground(name: string): State {
  const [s, set] = useState<State>({ type: 'state', asks: [], connected: false })
  useEffect(() => {
    let port: chrome.runtime.Port
    let gone = false
    const open = () => {
      port = api.runtime.connect({ name })
      port.onMessage.addListener((m: State) => set(m))
      // Chrome stops the worker now and then; asking again starts it.
      port.onDisconnect.addListener(() => !gone && setTimeout(open, 500))
    }
    open()
    return () => {
      gone = true
      port.disconnect()
    }
  }, [name])
  return s
}

export interface Tab {
  id: number
  windowId: number
  title: string
  url: string
}

/** The tab in front in this window. */
export function useTab(): Tab | null {
  const [tab, set] = useState<Tab | null>(null)
  useEffect(() => {
    const read = () =>
      void api.tabs.query({ active: true, currentWindow: true }).then(([t]) => set(t?.id === undefined ? null : { id: t.id, windowId: t.windowId, title: t.title ?? '', url: t.url ?? '' }))
    read()
    api.tabs.onActivated.addListener(read)
    api.tabs.onUpdated.addListener(read)
    return () => {
      api.tabs.onActivated.removeListener(read)
      api.tabs.onUpdated.removeListener(read)
    }
  }, [])
  return tab
}
