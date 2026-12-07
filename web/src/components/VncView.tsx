import RFB from '@novnc/novnc'
import { Monitor } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { wsUrl } from '../api'

/** Live desktop of a VM (x11vnc inside the guest) via noVNC. */
export function VncView({ vmId, viewOnly = false, label }: { vmId: string; viewOnly?: boolean; label?: string }) {
  const el = useRef<HTMLDivElement>(null)
  const [state, setState] = useState<'connecting' | 'open' | 'failed'>('connecting')
  const [reason, setReason] = useState('')

  useEffect(() => {
    if (!el.current) return
    setState('connecting')
    const rfb = new RFB(el.current, wsUrl(`/api/vms/${vmId}/vnc`), { shared: true, wsProtocols: ['binary'] })
    rfb.scaleViewport = true
    rfb.viewOnly = viewOnly
    rfb.background = '#050505'
    rfb.addEventListener('connect', () => setState('open'))
    rfb.addEventListener('disconnect', (e) => {
      setState('failed')
      setReason((e as CustomEvent<{ clean: boolean }>).detail?.clean ? 'Disconnected' : 'No desktop on this VM (use a desktop image) or it is not running.')
    })
    return () => {
      try {
        rfb.disconnect()
      } catch {
        /* already closed */
      }
    }
  }, [vmId, viewOnly])

  return (
    <div className="relative h-full w-full bg-[#050505]">
      <div ref={el} className="h-full w-full" />
      {state !== 'open' && (
        <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 text-center">
          <Monitor size={20} className="text-fg-3" />
          <span className="font-mono text-[12px] text-fg-3">{state === 'connecting' ? `${label ?? 'desktop'} · connecting…` : reason}</span>
        </div>
      )}
    </div>
  )
}
