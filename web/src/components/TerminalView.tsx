import { FitAddon } from '@xterm/addon-fit'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useEffect, useRef, useState } from 'react'
import { wsUrl } from '../api'
import { t } from '../i18n'

/** Interactive shell inside a VM, bridged over /api/vms/{id}/terminal. */
export function TerminalView({ vmId, onSize }: { vmId: string; onSize?: (s: string) => void }) {
  const el = useRef<HTMLDivElement>(null)
  const [state, setState] = useState<'connecting' | 'open' | 'closed'>('connecting')
  const [nonce, setNonce] = useState(0)

  useEffect(() => {
    if (!el.current) return
    const term = new Terminal({
      fontFamily: '"Geist Mono Variable", ui-monospace, monospace',
      fontSize: 13,
      lineHeight: 1.35,
      cursorBlink: true,
      theme: { background: '#050505', foreground: '#e5e5e5', cursor: '#fafafa', selectionBackground: '#3b82f655', green: '#22c55e', red: '#ef4444', yellow: '#f59e0b', blue: '#3b82f6' },
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.open(el.current)
    fit.fit()
    const ws = new WebSocket(wsUrl(`/api/vms/${vmId}/terminal?cols=${term.cols}&rows=${term.rows}`))
    ws.binaryType = 'arraybuffer'
    const enc = new TextEncoder()
    ws.onopen = () => {
      setState('open')
      term.focus()
    }
    ws.onmessage = (e) => term.write(typeof e.data === 'string' ? e.data : new Uint8Array(e.data))
    ws.onclose = (e) => {
      setState('closed')
      term.write(`\r\n\x1b[90m[${t('term.disconnected')}${e.reason ? `: ${e.reason}` : ''}]\x1b[0m\r\n`)
    }
    const d1 = term.onData((d) => ws.readyState === WebSocket.OPEN && ws.send(enc.encode(d)))
    const d2 = term.onResize(({ cols, rows }) => {
      onSize?.(`${cols}×${rows}`)
      if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: 'resize', cols, rows }))
    })
    onSize?.(`${term.cols}×${term.rows}`)
    const ro = new ResizeObserver(() => fit.fit())
    ro.observe(el.current)
    return () => {
      ro.disconnect()
      d1.dispose()
      d2.dispose()
      ws.close()
      term.dispose()
    }
  }, [vmId, nonce, onSize])

  return (
    <div className="relative h-full bg-[#050505]">
      <div ref={el} className="h-full" />
      {state === 'closed' && (
        <button onClick={() => (setState('connecting'), setNonce(nonce + 1))} className="absolute top-3 right-3 cursor-pointer rounded-ui border border-line-strong bg-surface px-3 py-1 text-[12px] hover:bg-raised">
          {t('term.reconnect')}
        </button>
      )}
    </div>
  )
}
