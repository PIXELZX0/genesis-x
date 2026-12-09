import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Ellipsis, Plus } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { api, del, patch, post, type Agent } from '../api'
import { Button, Copyable, ErrorText, Field, Input, Modal, Panel, Segmented, Toggle, cx } from '../components/ui'
import { ago } from '../format'
import { t, tr } from '../i18n'

type HookEvent = 'before_tool' | 'after_tool' | 'run_end'

export interface Hook {
  id: string
  event: HookEvent
  url: string
  tools: string[]
  blocking: boolean
  timeout_ms: number
  enabled: boolean
  last_status: string | null
  last_at: string | null
}

/** The Hooks panel of the Harness tab. Changes apply at once, not with Save. */
export function HooksPanel({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const key = ['hooks', agent.id]
  const hooks = useQuery({ queryKey: key, queryFn: () => api<Hook[]>(`/api/agents/${agent.id}/hooks`), refetchInterval: 15000 })
  const [editing, setEditing] = useState<Hook | 'new' | null>(null)
  const [secret, setSecret] = useState<string | null>(null)
  const toggle = useMutation({
    mutationFn: (h: Hook) => patch(`/api/agents/${agent.id}/hooks/${h.id}`, { enabled: !h.enabled }),
    onSettled: () => qc.invalidateQueries({ queryKey: key }),
  })
  const list = hooks.data ?? []
  return (
    <Panel title={t('hooks.title')}>
      {list.map((h) => (
        <div key={h.id} className="flex items-center gap-3 border-b border-line px-4 py-3">
          <span className="w-[92px] shrink-0">
            <span className="rounded-[4px] border border-line-strong px-1.5 py-0.5 font-mono text-[11px] text-fg-2">{tr('hooks.event', h.event)}</span>
          </span>
          <div className="min-w-0 flex-1">
            <p className="truncate font-mono text-[12.5px]">{h.url}</p>
            <p className="truncate text-[12px] text-fg-3">
              {h.event === 'run_end' ? t('hooks.everyRun') : h.tools.length ? h.tools.join(', ') : t('hooks.allTools')}
              {h.blocking && ` · ${t('hooks.blockingNote')}`}
            </p>
          </div>
          <span className="flex w-[100px] shrink-0 items-center gap-1.5 font-mono text-[11px] text-fg-2">
            {h.last_status ? (
              <>
                <span className={cx('size-[7px] rounded-full', /^2\d\d$/.test(h.last_status) ? 'bg-ok' : 'bg-err')} />
                {h.last_status} · {ago(h.last_at)}
              </>
            ) : (
              <span className="text-fg-3">{t('hooks.notYet')}</span>
            )}
          </span>
          <Toggle checked={h.enabled} onChange={() => toggle.mutate(h)} />
          <HookMenu agent={agent} hook={h} onEdit={() => setEditing(h)} onSecret={setSecret} />
        </div>
      ))}
      <div className="flex items-center justify-between px-4 py-2.5">
        <button type="button" onClick={() => setEditing('new')} className="flex cursor-pointer items-center gap-2 text-[13px] hover:text-fg">
          <Plus size={14} /> {t('hooks.add')}
        </button>
        <span className="font-mono text-[11px] text-fg-3">{t('hooks.signed')}</span>
      </div>
      {list.length === 0 && <p className="border-t border-line px-4 py-2.5 text-[12.5px] leading-relaxed text-fg-3">{t('hooks.help')}</p>}
      {editing && (
        <HookModal
          agent={agent}
          hook={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onCreated={(s) => {
            setEditing(null)
            setSecret(s)
          }}
        />
      )}
      {secret && (
        <Modal title={t('hooks.secretTitle')} subtitle={t('hooks.secretBody')} onClose={() => setSecret(null)} footer={<Button variant="primary" onClick={() => setSecret(null)}>{t('common.done')}</Button>}>
          <Copyable value={secret} />
          <p className="text-[12.5px] leading-relaxed text-fg-3">{t('hooks.verify')}</p>
        </Modal>
      )}
    </Panel>
  )
}

function HookMenu({ agent, hook, onEdit, onSecret }: { agent: Agent; hook: Hook; onEdit: () => void; onSecret: (s: string) => void }) {
  const qc = useQueryClient()
  const [open, setOpen] = useState(false)
  const [result, setResult] = useState<string | null>(null)
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!open) return
    const h = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false)
    window.addEventListener('mousedown', h)
    return () => window.removeEventListener('mousedown', h)
  }, [open])
  const base = `/api/agents/${agent.id}/hooks/${hook.id}`
  const done = () => qc.invalidateQueries({ queryKey: ['hooks', agent.id] })
  const test = useMutation({
    mutationFn: () => post<{ ok: boolean; error?: string }>(`${base}/test`),
    onSuccess: (r) => setResult(r.ok ? t('hooks.testOk') : t('hooks.testFailed', { error: r.error ?? '' })),
    onSettled: done,
  })
  const rotate = useMutation({ mutationFn: () => post<{ secret: string }>(`${base}/rotate`), onSuccess: (r) => onSecret(r.secret) })
  const remove = useMutation({ mutationFn: () => del(base), onSettled: done })
  const item = 'block w-full cursor-pointer px-3 py-1.5 text-left text-[13px] hover:bg-line/50'
  return (
    <div ref={ref} className="relative">
      <button type="button" onClick={() => setOpen(!open)} className="cursor-pointer text-fg-3 hover:text-fg">
        <Ellipsis size={16} />
      </button>
      {open && (
        <div className="absolute top-6 right-0 z-20 w-[170px] rounded-ui border border-line-strong bg-surface py-1 shadow-xl">
          <button type="button" className={item} onClick={() => (setOpen(false), onEdit())}>
            {t('common.edit')}
          </button>
          <button type="button" className={item} onClick={() => (setOpen(false), test.mutate())}>
            {t('hooks.test')}
          </button>
          <button type="button" className={item} onClick={() => (setOpen(false), rotate.mutate())}>
            {t('hooks.rotate')}
          </button>
          <button type="button" className={cx(item, 'text-err')} onClick={() => (setOpen(false), confirm(t('hooks.deleteConfirm', { url: hook.url })) && remove.mutate())}>
            {t('common.delete')}
          </button>
        </div>
      )}
      {result && (
        <Modal title={t('hooks.test')} onClose={() => setResult(null)} footer={<Button onClick={() => setResult(null)}>{t('common.close')}</Button>}>
          <p className="font-mono text-[13px]">{result}</p>
        </Modal>
      )}
    </div>
  )
}

function HookModal({ agent, hook, onClose, onCreated }: { agent: Agent; hook: Hook | null; onClose: () => void; onCreated: (secret: string) => void }) {
  const qc = useQueryClient()
  const [f, setF] = useState({
    event: hook?.event ?? ('before_tool' as HookEvent),
    url: hook?.url ?? '',
    tools: hook?.tools.join(', ') ?? '',
    blocking: hook?.blocking ?? true,
    timeout: String((hook?.timeout_ms ?? 5000) / 1000),
  })
  const save = useMutation({
    mutationFn: () => {
      const body = {
        event: f.event,
        url: f.url.trim(),
        tools: f.event === 'run_end' ? [] : f.tools.split(',').map((x) => x.trim()).filter(Boolean),
        blocking: f.event === 'before_tool' && f.blocking,
        timeout_ms: Math.round(Number(f.timeout) * 1000),
      }
      return hook ? patch(`/api/agents/${agent.id}/hooks/${hook.id}`, body) : post<{ secret: string }>(`/api/agents/${agent.id}/hooks`, body)
    },
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['hooks', agent.id] })
      const s = (r as { secret?: string }).secret
      if (s) onCreated(s)
      else onClose()
    },
  })
  return (
    <Modal
      title={hook ? t('hooks.edit') : t('hooks.add')}
      subtitle={t('hooks.modalSub')}
      onClose={onClose}
      width={600}
      footer={
        <>
          <ErrorText error={save.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!f.url.trim() || save.isPending} onClick={() => save.mutate()}>
            {hook ? t('common.save') : t('hooks.add')}
          </Button>
        </>
      }
    >
      <Field label={t('hooks.event')}>
        <Segmented
          value={f.event}
          onChange={(event) => setF({ ...f, event })}
          options={[
            { id: 'before_tool', label: t('hooks.before') },
            { id: 'after_tool', label: t('hooks.after') },
            { id: 'run_end', label: t('hooks.end') },
          ]}
        />
      </Field>
      <Field label="URL">
        <Input mono autoFocus value={f.url} placeholder="https://" onChange={(e) => setF({ ...f, url: e.target.value })} />
      </Field>
      {f.event !== 'run_end' && (
        <Field label={t('hooks.tools')} hint={t('hooks.toolsHint')}>
          <Input mono value={f.tools} placeholder="bash, mcp" onChange={(e) => setF({ ...f, tools: e.target.value })} />
        </Field>
      )}
      {f.event === 'before_tool' && (
        <div className="flex items-center justify-between gap-4">
          <div>
            <p className="text-[14px]">{t('hooks.blocking')}</p>
            <p className="text-[12.5px] text-fg-3">{t('hooks.blockingSub')}</p>
          </div>
          <Toggle checked={f.blocking} onChange={(blocking) => setF({ ...f, blocking })} />
        </div>
      )}
      <Field label={t('hooks.timeout')} className="w-[140px]">
        <Input mono inputMode="decimal" value={f.timeout} onChange={(e) => setF({ ...f, timeout: e.target.value })} />
      </Field>
    </Modal>
  )
}
