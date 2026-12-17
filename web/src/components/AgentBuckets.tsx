import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Database, Plus, TriangleAlert, Users } from 'lucide-react'
import { useState } from 'react'
import { api, put, type Agent, type AgentBuckets as Grants } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { bucketsKey } from '../pages/Storage'
import { Button, Empty, ErrorText, Modal, Panel, Segmented, Tag } from './ui'

type Access = 'off' | 'read' | 'write'

/** The buckets an agent may use through its s3 tool. */
export function AgentBuckets({ agent }: { agent: Agent }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const key = ['agent-buckets', agent.id]
  const [picking, setPicking] = useState(false)
  const g = useQuery({ queryKey: key, queryFn: () => api<Grants>(`/api/agents/${agent.id}/buckets`) })
  const set = useMutation({
    mutationFn: (buckets: { id: string; access: 'read' | 'write' }[]) => put<Grants>(`/api/agents/${agent.id}/buckets`, { buckets }),
    onSuccess: (d) => {
      qc.setQueryData(key, d)
      qc.invalidateQueries({ queryKey: bucketsKey(org.id) })
      qc.invalidateQueries({ queryKey: ['agent', agent.id] })
      setPicking(false)
    },
  })
  const d = g.data
  if (!d || (!d.buckets.length && !d.available.length && !d.all_agents.length)) return null
  const has = d.buckets.length + d.all_agents.length > 0
  return (
    <Panel
      title={t('agent.buckets.title')}
      action={
        d.can_manage &&
        d.available.length > 0 && (
          <Button size="sm" icon={<Plus size={14} />} onClick={() => setPicking(true)}>
            {t('agent.buckets.give')}
          </Button>
        )
      }
    >
      {!agent.tools.includes('storage') && has && (
        <p className="flex items-center gap-2 border-b border-line px-4 py-2 text-[12.5px] text-warn">
          <TriangleAlert size={13} /> {t('agent.buckets.off')}
        </p>
      )}
      {!has ? (
        <Empty icon={<Database size={22} />} title={t('agent.buckets.none')}>
          {t('agent.buckets.noneBody')}
        </Empty>
      ) : (
        [...d.buckets.map((b) => ({ ...b, all: false })), ...d.all_agents.map((b) => ({ ...b, all: true }))].map((b) => (
          <div key={b.id} className="flex items-center gap-3 border-b border-line px-4 py-3 last:border-b-0">
            <span className="flex size-8 items-center justify-center rounded-ui border border-line text-fg-2">
              <Database size={14} />
            </span>
            <div className="min-w-0 flex-1">
              <p className="truncate text-[14px]">{b.name}</p>
              <p className="truncate font-mono text-[11.5px] text-fg-3">{b.bucket}</p>
            </div>
            {b.all && (
              <Tag tone="ok">
                <span className="flex items-center gap-1" title={t('agent.buckets.allAgentsHint')}>
                  <Users size={11} /> {t('agent.buckets.allAgents')}
                </span>
              </Tag>
            )}
            <Tag tone={b.access === 'write' ? 'warn' : undefined}>{b.access === 'write' ? t('agent.buckets.write') : t('agent.buckets.read')}</Tag>
          </div>
        ))
      )}
      <ErrorText error={set.error} />
      {picking && <Pick grants={d} onClose={() => setPicking(false)} onSave={(v) => set.mutate(v)} saving={set.isPending} name={agent.name} />}
    </Panel>
  )
}

function Pick({ grants, name, onClose, onSave, saving }: { grants: Grants; name: string; onClose: () => void; onSave: (v: { id: string; access: 'read' | 'write' }[]) => void; saving: boolean }) {
  const [sel, setSel] = useState<Record<string, Access>>(() => Object.fromEntries(grants.buckets.map((b) => [b.id, b.access])))
  // Buckets given by someone else that this person cannot manage stay as they are.
  const kept = grants.buckets.filter((b) => !grants.available.some((a) => a.id === b.id))
  const save = () =>
    onSave([
      ...kept.map((b) => ({ id: b.id, access: b.access })),
      ...Object.entries(sel)
        .filter(([id, a]) => a !== 'off' && grants.available.some((b) => b.id === id))
        .map(([id, a]) => ({ id, access: a as 'read' | 'write' })),
    ])
  return (
    <Modal
      title={t('agent.buckets.pickTitle', { name })}
      subtitle={t('agent.buckets.pickSub')}
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={saving} onClick={save}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <div className="rounded-ui border border-line">
        {grants.available.map((b) => (
          <div key={b.id} className="flex items-center gap-3 border-b border-line px-3 py-2.5 last:border-b-0">
            <Database size={14} className="text-fg-2" />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[14px]">{b.name}</span>
              <span className="block truncate font-mono text-[11.5px] text-fg-3">
                {b.bucket}
                {b.prefix && `/${b.prefix}`}
              </span>
            </span>
            <Segmented
              value={sel[b.id] ?? 'off'}
              onChange={(v) => setSel({ ...sel, [b.id]: v })}
              options={[
                { id: 'off', label: t('agent.buckets.none2') },
                { id: 'read', label: t('agent.buckets.read') },
                { id: 'write', label: t('agent.buckets.write') },
              ]}
              className="!p-[2px] [&>button]:!px-2 [&>button]:!py-0.5 [&>button]:!text-[12px]"
            />
          </div>
        ))}
      </div>
    </Modal>
  )
}
