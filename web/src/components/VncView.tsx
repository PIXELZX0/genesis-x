import RFB from '@novnc/novnc'
import { Monitor } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { t } from '../i18n'
import { socketAddress, socketProtocols } from '../server'

/** Live desktop of a VM (x11vnc inside the VM) via noVNC. `path` overrides the socket,
 * e.g. a takeover's `/api/approvals/{id}/vnc`. */
export function VncView({ vmId, viewOnly = false, label, path }: { vmId: string; viewOnly?: boolean; label?: string; path?: string }) {
  const el = useRef<HTMLDivElement>(null)
  const [state, setState] = useState<'connecting' | 'open' | 'failed'>('connecting')
  const [reason, setReason] = useState('')

  useEffect(() => {
    if (!el.current) return
    setState('connecting')
    const rfb = new RFB(el.current, socketAddress(path ?? `/api/vms/${vmId}/vnc`), { shared: true, wsProtocols: socketProtocols(['binary']) })
    rfb.scaleViewport = true
    rfb.viewOnly = viewOnly
    rfb.background = '#050505'
    rfb.addEventListener('connect', () => setState('open'))
    rfb.addEventListener('disconnect', (e) => {
      setState('failed')
      setReason((e as CustomEvent<{ clean: boolean }>).detail?.clean ? t('vnc.disconnected') : t('vnc.noDesktop'))
    })
    return () => {
      try {
        rfb.disconnect()
      } catch {
        /* already closed */
      }
    }
  }, [vmId, viewOnly, path])

  return (
    <div className="relative h-full w-full bg-[#050505]">
      <div ref={el} className="h-full w-full" />
      {state !== 'open' && (
        <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 text-center">
          <Monitor size={20} className="text-fg-3" />
          <span className="font-mono text-[12px] text-fg-3">{state === 'connecting' ? t('vnc.connecting', { label: label ?? t('vnc.desktop') }) : reason}</span>
        </div>
      )}
    </div>
  )
}
