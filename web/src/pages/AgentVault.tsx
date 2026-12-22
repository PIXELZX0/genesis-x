import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Lock, Plus, TriangleAlert } from 'lucide-react'
import { useState } from 'react'
import { api, put, type Agent, type VaultItem } from '../api'
import { Button, Tick, Empty, ErrorText, Modal, Panel, Tag } from '../components/ui'
import { VaultGate } from '../components/VaultGate'
import { useOrg } from '../ctx'
import { ago } from '../format'
import { t } from '../i18n'
import { KindIcon, scopeLabel, useVault, vaultKey } from './Vault'

/** The agent's Vault tab: which vault items it may use. */
export function AgentVault({ agent }: { agent: Agent }) {
  return (
    <VaultGate>
      <AgentVaultItems agent={agent} />
    </VaultGate>
  )
}

function AgentVaultItems({ agent }: { agent: Agent }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [picking, setPicking] = useState(false)
  const key = ['agent-vault', agent.id]
  const items = useQuery({ queryKey: key, queryFn: () => api<VaultItem[]>(`/api/agents/${agent.id}/vault`) })
  const set = useMutation({
    mutationFn: (ids: string[]) => put<VaultItem[]>(`/api/agents/${agent.id}/vault`, { items: ids }),
    onSuccess: (d) => {
      qc.setQueryData(key, d)
      qc.invalidateQueries({ queryKey: vaultKey(org.id) })
      setPicking(false)
    },
  })
  const ids = items.data?.map((i) => i.id) ?? []
  return (
    <div className="flex flex-col gap-4">
      {!agent.tools.includes('vault') && !!items.data?.length && (
        <p className="flex items-center gap-2 rounded-ui border border-warn/40 bg-warn/10 px-3 py-2 text-[13px] text-warn">
          <TriangleAlert size={14} /> {t('agent.vault.off')}
        </p>
      )}
      <Panel
        title={t('agent.vault.title')}
        action={
          agent.can_manage && (
            <Button size="sm" icon={<Plus size={14} />} onClick={() => setPicking(true)}>
              {t('agent.vault.give')}
            </Button>
          )
        }
      >
        <p className="border-b border-line px-4 py-3 text-[13px] text-fg-2">{t('agent.vault.body')}</p>
        {items.data?.length === 0 ? (
          <Empty icon={<Lock size={22} />} title={t('agent.vault.none')} />
        ) : (
          items.data?.map((i) => (
            <div key={i.id} className="flex items-center gap-3 border-b border-line px-4 py-3 last:border-b-0">
              <span className="flex size-8 items-center justify-center rounded-ui border border-line text-fg-2">
                <KindIcon item={i} />
              </span>
              <div className="min-w-0 flex-1">
                <p className="truncate text-[14px]">{i.name}</p>
                <p className="truncate font-mono text-[11.5px] text-fg-3">
                  {i.hidden
                    ? t('agent.vault.hidden')
                    : [i.kind === 'api_key' ? `$${i.env_name}` : i.sites?.join(', ') || t('vault.noSite'), i.last_used_at ? t('time.ago', { t: ago(i.last_used_at) }) : t('time.never')].join(' · ')}
                </p>
              </div>
              <Tag>{scopeLabel(i)}</Tag>
              {agent.can_manage && (
                <Button size="sm" variant="ghost" onClick={() => set.mutate(ids.filter((x) => x !== i.id))}>
                  {t('agent.vault.remove')}
                </Button>
              )}
            </div>
          ))
        )}
      </Panel>
      <ErrorText error={set.error} />
      {picking && <Pick agent={agent} have={ids} onClose={() => setPicking(false)} onSave={(v) => set.mutate(v)} saving={set.isPending} />}
    </div>
  )
}

function Pick({ agent, have, onClose, onSave, saving }: { agent: Agent; have: string[]; onClose: () => void; onSave: (ids: string[]) => void; saving: boolean }) {
  const vault = useVault()
  const [sel, setSel] = useState<string[]>(have)
  const choices = (vault.data ?? []).filter((i) => i.can_manage)
  // Items given by someone else that this person cannot manage stay given.
  const kept = have.filter((h) => !choices.some((c) => c.id === h))
  return (
    <Modal
      title={t('agent.vault.pickTitle', { name: agent.name })}
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={saving} onClick={() => onSave([...new Set([...sel, ...kept])])}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      {choices.length === 0 ? (
        <Empty icon={<Lock size={22} />} title={t('vault.none')}>
          {t('vault.noneBody')}
        </Empty>
      ) : (
        <div className="rounded-ui border border-line">
          {choices.map((i) => {
            const on = sel.includes(i.id)
            return (
              <button
                key={i.id}
                type="button"
                role="checkbox"
                aria-checked={on}
                onClick={() => setSel(on ? sel.filter((s) => s !== i.id) : [...sel, i.id])}
                className="flex w-full cursor-pointer items-center gap-3 border-b border-line px-3 py-2.5 text-left last:border-b-0 hover:bg-raised/40"
              >
                <Tick checked={on} />
                <span className="text-fg-2">
                  <KindIcon item={i} />
                </span>
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[14px]">{i.name}</span>
                  <span className="block truncate font-mono text-[11.5px] text-fg-3">{i.kind === 'api_key' ? `$${i.env_name}` : i.sites?.join(', ') || t('vault.noSite')}</span>
                </span>
                <Tag>{scopeLabel(i)}</Tag>
              </button>
            )
          })}
        </div>
      )}
    </Modal>
  )
}
