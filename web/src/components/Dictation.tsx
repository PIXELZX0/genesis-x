/**
 * Dictation into a message box with the organization's speech-to-text model
 * (Providers › Speech to text). With a live model (ElevenLabs, OpenAI, Gemini) the
 * microphone streams 16 kHz PCM to `/api/orgs/{org}/speech/live` and words appear
 * while people speak; otherwise the recording is sent to `/speech/transcribe` when
 * they stop.
 */
import { useQuery } from '@tanstack/react-query'
import { LoaderCircle, Mic } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { ApiError, type SpeechConfig } from '../api'
import { t } from '../i18n'
import { getRemote, openSocket, request } from '../server'
import { stopAudio } from './Audio'
import { roundTool } from './MessageBox'
import { cx } from './ui'

function errorName(e: unknown): string {
  return e instanceof Error || e instanceof DOMException ? e.name : ''
}

/**
 * Why the microphone did not start. Browsers answer NotAllowedError both when the
 * person refused and when the system refused the browser (macOS or Windows privacy
 * settings), so a site permission that is already granted points at the system.
 */
async function micError(e: unknown): Promise<string> {
  const name = errorName(e)
  const message = e instanceof Error || e instanceof DOMException ? e.message : String(e)
  if (name === 'NotFoundError' || name === 'DevicesNotFoundError') return t('chat.micNotFound')
  if (name === 'NotReadableError' || name === 'TrackStartError' || name === 'AbortError') return t('chat.micBusy')
  if (name === 'NotAllowedError' || name === 'SecurityError' || name === 'PermissionDeniedError') {
    let site: PermissionState | undefined
    try {
      site = (await navigator.permissions.query({ name: 'microphone' as PermissionName })).state
    } catch {
      // Firefox before 131 cannot be asked about the microphone.
    }
    if (site === 'granted' || /system/i.test(message)) return t('chat.micSystem')
    return t('chat.micDenied')
  }
  return t('chat.micFailed', { error: message || name })
}

export type DictationState = 'idle' | 'starting' | 'listening' | 'transcribing'

const RATE = 16000

/** Turns Float32 microphone samples into 16-bit PCM and hands them to the page. */
const WORKLET = `
class GxPcm extends AudioWorkletProcessor {
  constructor() { super(); this.buf = []; this.n = 0 }
  process(inputs) {
    const ch = inputs[0] && inputs[0][0]
    if (ch) {
      const out = new Int16Array(ch.length)
      for (let i = 0; i < ch.length; i++) { const s = Math.max(-1, Math.min(1, ch[i])); out[i] = s < 0 ? s * 0x8000 : s * 0x7fff }
      this.buf.push(out); this.n += out.length
      // About 100 ms per message.
      if (this.n >= sampleRate / 10) {
        const all = new Int16Array(this.n); let o = 0
        for (const b of this.buf) { all.set(b, o); o += b.length }
        this.port.postMessage(all.buffer, [all.buffer]); this.buf = []; this.n = 0
      }
    }
    return true
  }
}
registerProcessor('gx-pcm', GxPcm)
`

/** Joins dictated text onto what is already written, with one space between. */
export function joinText(a: string, b: string) {
  const x = a.replace(/\s+$/, ''),
    y = b.trim()
  if (!y) return a
  if (!x) return y
  return x.endsWith('\n') ? x + y : `${x} ${y}`
}

export function useSpeechConfig(orgId: string) {
  return useQuery({
    queryKey: ['speech', orgId],
    queryFn: async () => {
      const res = await request(`/api/orgs/${orgId}/speech`)
      // Servers before 0.7.5 have no speech to text.
      if (!res.ok) return { enabled: false, live: false } as SpeechConfig
      return (await res.json()) as SpeechConfig
    },
    staleTime: 60_000,
  })
}

/**
 * `onText` gets each finished piece of text; `partial` is what is being spoken now.
 */
export function useDictation(orgId: string, onText: (text: string) => void) {
  const cfg = useSpeechConfig(orgId).data
  const [state, setState] = useState<DictationState>('idle')
  const [partial, setPartial] = useState('')
  const [error, setError] = useState<string>()
  const cleanup = useRef<() => void>(() => {})
  const stopRef = useRef<() => void>(() => {})
  const emit = useRef(onText)
  emit.current = onText

  useEffect(() => () => cleanup.current(), [])

  async function microphone() {
    // Or the microphone would hear what is being read out.
    stopAudio()
    if (!navigator.mediaDevices?.getUserMedia) throw new Error(t('chat.micUnavailable'))
    try {
      return await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } })
    } catch (e) {
      // A device that cannot meet the settings still records without them.
      if (errorName(e) === 'OverconstrainedError') {
        try {
          return await navigator.mediaDevices.getUserMedia({ audio: true })
        } catch (e2) {
          throw new Error(await micError(e2))
        }
      }
      throw new Error(await micError(e))
    }
  }

  async function startLive() {
    const stream = await microphone()
    const ctx = new AudioContext({ sampleRate: RATE })
    const url = URL.createObjectURL(new Blob([WORKLET], { type: 'application/javascript' }))
    await ctx.audioWorklet.addModule(url)
    URL.revokeObjectURL(url)
    const source = ctx.createMediaStreamSource(stream)
    const node = new AudioWorkletNode(ctx, 'gx-pcm')
    const ws = openSocket(`/api/orgs/${orgId}/speech/live?sample_rate=${ctx.sampleRate}`)
    ws.binaryType = 'arraybuffer'
    let mic = true
    const stopMic = () => {
      if (!mic) return
      mic = false
      node.port.onmessage = null
      source.disconnect()
      node.disconnect()
      stream.getTracks().forEach((tr) => tr.stop())
      ctx.close().catch(() => {})
    }
    node.port.onmessage = (e) => ws.readyState === WebSocket.OPEN && ws.send(e.data as ArrayBuffer)
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data)) as { type: string; text?: string; error?: string }
      if (m.type === 'ready') {
        source.connect(node)
        setState('listening')
      } else if (m.type === 'partial') setPartial(m.text ?? '')
      else if (m.type === 'final') {
        setPartial('')
        if (m.text) emit.current(m.text)
      } else if (m.type === 'error') setError(m.error)
    }
    ws.onclose = () => {
      stopMic()
      setPartial('')
      setState('idle')
    }
    stopRef.current = () => {
      stopMic()
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: 'stop' }))
        setState('transcribing')
      } else ws.close()
    }
    cleanup.current = () => {
      stopMic()
      ws.onclose = null
      ws.close()
    }
  }

  async function startRecording() {
    const stream = await microphone()
    const type = ['audio/webm;codecs=opus', 'audio/mp4', 'audio/ogg;codecs=opus'].find((m) => MediaRecorder.isTypeSupported(m))
    const rec = new MediaRecorder(stream, type ? { mimeType: type } : undefined)
    const chunks: Blob[] = []
    rec.ondataavailable = (e) => e.data.size && chunks.push(e.data)
    rec.onstop = async () => {
      stream.getTracks().forEach((tr) => tr.stop())
      const blob = new Blob(chunks, { type: rec.mimeType || type || 'audio/webm' })
      if (!blob.size) return setState('idle')
      setState('transcribing')
      try {
        const res = await request(`/api/orgs/${orgId}/speech/transcribe`, { method: 'POST', body: blob, headers: { 'content-type': blob.type } })
        const data = await res.json().catch(() => ({}))
        if (!res.ok) throw new ApiError(res.status, data?.error ?? res.statusText)
        if (data.text) emit.current(data.text)
      } catch (e) {
        setError((e as Error).message)
      } finally {
        setState('idle')
      }
    }
    rec.start()
    setState('listening')
    stopRef.current = () => rec.state !== 'inactive' && rec.stop()
    cleanup.current = () => {
      rec.onstop = null
      if (rec.state !== 'inactive') rec.stop()
      stream.getTracks().forEach((tr) => tr.stop())
    }
  }

  async function start() {
    setError(undefined)
    setPartial('')
    setState('starting')
    try {
      await (cfg?.live ? startLive() : startRecording())
    } catch (e) {
      cleanup.current()
      setError((e as Error).message)
      setState('idle')
    }
  }

  return {
    available: !!cfg?.enabled,
    live: !!cfg?.live,
    state,
    partial,
    error,
    toggle: () => (state === 'idle' ? start() : state === 'listening' ? stopRef.current() : undefined),
    clearError: () => setError(undefined),
  }
}

/** The microphone button of a message box. */
export function MicButton({ d }: { d: ReturnType<typeof useDictation> }) {
  // Browsers do not ask for the microphone in an extension's side panel.
  if (!d.available || getRemote()) return null
  const on = d.state === 'listening'
  const busy = d.state === 'starting' || d.state === 'transcribing'
  const label = on ? t('chat.dictateStop') : t('chat.dictate')
  return (
    <button
      type="button"
      data-testid="dictate"
      disabled={busy}
      onClick={d.toggle}
      title={label}
      aria-label={label}
      aria-pressed={on}
      className={cx(roundTool, 'relative', on && '!text-err')}
    >
      {busy ? <LoaderCircle size={17} aria-hidden className="animate-spin" /> : <Mic size={17} aria-hidden />}
      {on && <span className="absolute top-1.5 right-1.5 size-1.5 animate-pulse rounded-full bg-err" />}
    </button>
  )
}

/** What the microphone hears, under the message box's text. */
export function DictationStatus({ d }: { d: ReturnType<typeof useDictation> }) {
  if (d.state === 'idle' || d.state === 'starting') return null
  return (
    <div className="flex min-w-0 items-center gap-2 px-3 pb-1 font-mono text-[12px] text-fg-3" data-testid="dictation-status">
      <span className="shrink-0">{d.state === 'transcribing' ? t('chat.transcribing') : t('chat.listening')}</span>
      {/* The newest words stay in view: a long sentence is cut at its start. */}
      {d.partial && (
        <span className="flex min-w-0 justify-end overflow-hidden whitespace-nowrap text-fg-2">
          <span>{d.partial}</span>
        </span>
      )}
    </div>
  )
}
