/**
 * Playing speech: replies read aloud and voice messages. One thing plays at a time;
 * starting another stops it.
 */
import { useEffect, useSyncExternalStore } from 'react'
import { LoaderCircle, Pause, Play } from 'lucide-react'
import { t } from '../i18n'
import { cx } from './ui'

interface Playing {
  key: string
  state: 'loading' | 'playing' | 'paused' | 'error'
  time: number
  duration: number
  error?: string
}

let playing: Playing | null = null
const listeners = new Set<() => void>()
/** Audio already fetched, so playing it again costs nothing. */
const fetched = new Map<string, string>()
const KEPT = 20
// A moment of silence: playing it in the click lets the real audio play once it arrives.
const SILENCE = 'data:audio/wav;base64,UklGRiYAAABXQVZFZm10IBAAAAABAAEAQB8AAIA+AAACABAAZGF0YQIAAAAAAA=='
let player: HTMLAudioElement | null = null

function set(next: Playing | null) {
  playing = next
  listeners.forEach((l) => l())
}

function element(): HTMLAudioElement {
  if (player) return player
  const a = new Audio()
  const update = (state?: Playing['state']) => {
    if (!playing || a.src === SILENCE) return
    set({ ...playing, state: state ?? playing.state, time: a.currentTime, duration: Number.isFinite(a.duration) ? a.duration : 0 })
  }
  a.addEventListener('playing', () => update('playing'))
  a.addEventListener('pause', () => !a.ended && playing?.state === 'playing' && update('paused'))
  a.addEventListener('timeupdate', () => update())
  a.addEventListener('loadedmetadata', () => update())
  a.addEventListener('ended', () => set(null))
  player = a
  return a
}

/** Drop what was fetched, so the next play fetches it again. */
export function forgetAudio(key: string) {
  if (playing?.key === key) stopAudio()
  const url = fetched.get(key)
  if (url) URL.revokeObjectURL(url)
  fetched.delete(key)
}

export function stopAudio() {
  if (!playing) return
  set(null)
  player?.pause()
}

/** Play what `load` gets, or pause and resume it when it is already on. */
export async function playAudio(key: string, load: () => Promise<Blob>) {
  const a = element()
  if (playing?.key === key) {
    if (playing.state === 'playing') return a.pause()
    if (playing.state === 'paused') return void a.play()
    if (playing.state === 'loading') return stopAudio()
  }
  a.pause()
  set({ key, state: 'loading', time: 0, duration: 0 })
  let url = fetched.get(key)
  if (!url) {
    a.src = SILENCE
    void a.play().catch(() => {})
  }
  try {
    if (!url) {
      url = URL.createObjectURL(await load())
      fetched.set(key, url)
      if (fetched.size > KEPT) {
        const [oldest, old] = fetched.entries().next().value!
        fetched.delete(oldest)
        URL.revokeObjectURL(old)
      }
    }
    // Something else was started, or this was stopped, while it loaded.
    if (playing?.key !== key) return
    a.src = url
    await a.play()
  } catch (e) {
    if (playing?.key === key) set({ key, state: 'error', time: 0, duration: 0, error: e instanceof Error ? e.message : String(e) })
  }
}

export function useAudio(key: string): Playing | null {
  return useSyncExternalStore(
    (l) => (listeners.add(l), () => listeners.delete(l)),
    () => (playing?.key === key ? playing : null),
  )
}

/** Reads a reply in the organization's voice. */
export async function readAloud(orgId: string, text: string): Promise<Blob> {
  const res = await fetch(`/api/orgs/${orgId}/speech/synthesize`, {
    method: 'POST',
    credentials: 'same-origin',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ text }),
  })
  if (!res.ok) {
    const body = (await res.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `HTTP ${res.status}`)
  }
  return res.blob()
}

async function download(href: string): Promise<Blob> {
  const res = await fetch(href, { credentials: 'same-origin' })
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  return res.blob()
}

const clock = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`

/** The play button, name and progress of an audio attachment. */
export function AudioBar({ id, name, className }: { id: string; name: string; className?: string }) {
  const href = `/api/attachments/${id}`
  const now = useAudio(href)
  // Leaving the chat stops what was playing in it.
  useEffect(() => () => void (playing?.key === href && stopAudio()), [href])
  const on = now?.state === 'playing'
  const part = now && now.duration ? now.time / now.duration : 0
  return (
    <div className={cx('flex items-center gap-2.5', className)}>
      <button
        type="button"
        className="flex size-[34px] shrink-0 cursor-pointer items-center justify-center rounded-[6px] bg-surface text-fg hover:bg-raised"
        aria-label={on ? t('chat.pause') : t('chat.play')}
        title={on ? t('chat.pause') : t('chat.play')}
        onClick={() => void playAudio(href, () => download(href))}
      >
        {now?.state === 'loading' ? <LoaderCircle size={15} className="animate-spin" /> : on ? <Pause size={15} /> : <Play size={15} />}
      </button>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <p className="truncate text-[13px] font-medium">{name}</p>
        <span className="truncate font-mono text-[11px] text-fg-3">
          {now?.state === 'error' ? now.error : now && now.duration ? `${clock(now.time)} / ${clock(now.duration)}` : t('chat.voiceMessage')}
        </span>
        <div className="h-[3px] overflow-hidden rounded-full bg-line-strong">
          <div className="h-full bg-fg" style={{ width: `${part * 100}%` }} />
        </div>
      </div>
    </div>
  )
}
