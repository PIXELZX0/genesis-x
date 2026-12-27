import { useEffect, useState, type ComponentType } from 'react'

/**
 * How the chat reaches the server. The panel is served by it and signs in with a cookie. The
 * browser extension (`web/extension`) shows the same chat from pages of its own: it sends every
 * request to `base` with a token.
 */
export interface Remote {
  base: string
  token: string
  /** Shows a page of the panel that is not here, in a tab. */
  open: (path: string) => void
  /** What it adds above the box messages are written in. */
  AboveComposer?: ComponentType
}

let remote: Remote | null = null
export const setRemote = (r: Remote | null) => void (remote = r)
export const getRemote = () => remote

/** `fetch` for a path of the server. */
export function request(path: string, init: RequestInit = {}) {
  if (!remote) return fetch(path, { ...init, credentials: 'same-origin' })
  const headers = new Headers(init.headers)
  headers.set('authorization', `Bearer ${remote.token}`)
  return fetch(remote.base + path, { ...init, headers, credentials: 'omit' })
}

/** A WebSocket's address and protocols: browsers send no headers with one, so the token goes as a protocol. */
export function socketAddress(path: string): string {
  const at = new URL(remote?.base ?? location.origin)
  return `${at.protocol === 'https:' ? 'wss:' : 'ws:'}//${at.host}${path}`
}
const tokenProtocol = () => (remote ? [`gx-token.${remote.token}`] : [])
export const socketProtocols = (own: string[]) => [...own, ...tokenProtocol()]
export const openSocket = (path: string) => (remote ? new WebSocket(socketAddress(path), ['genesis-x', ...tokenProtocol()]) : new WebSocket(socketAddress(path)))

/** The address of a picture on the server, for `<img>`: elsewhere than in the panel it is fetched with the token first. */
export function useServerPicture(path: string): string | undefined {
  const [src, setSrc] = useState(remote ? undefined : path)
  useEffect(() => {
    if (!remote) return setSrc(path)
    let url: string | undefined
    let gone = false
    request(path)
      .then((r) => (r.ok ? r.blob() : Promise.reject(new Error(r.statusText))))
      .then((b) => !gone && setSrc((url = URL.createObjectURL(b))))
      .catch(() => {})
    return () => {
      gone = true
      if (url) URL.revokeObjectURL(url)
    }
  }, [path])
  return src
}

/** The box of the open chat, for what is around it to add to the message being written. */
export interface ChatBox {
  addFiles: (files: File[]) => void
  addText: (text: string) => void
}
let box: ChatBox | null = null
const waiting = new Set<() => void>()
export const chatBox = () => box
export function setChatBox(b: ChatBox | null) {
  box = b
  if (b) waiting.forEach((f) => f())
}
/** Calls `f` whenever a chat opens. */
export function onChatBox(f: () => void) {
  waiting.add(f)
  return () => void waiting.delete(f)
}
