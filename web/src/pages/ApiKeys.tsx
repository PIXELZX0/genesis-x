import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRound, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, post, type ApiKey } from '../api'
import { Choice } from '../components/Choice'
import { Page } from '../components/Page'
import { askConfirm } from '../components/dialogs'
import { Select } from '../components/Select'
import { Button, Copyable, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Tag, Td, Th, Table } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, clock } from '../format'
import { t, tr } from '../i18n'


export default function ApiKeys() {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [creating, setCreating] = useState(false)
  const keys = useQuery({ queryKey: ['keys', org.id], queryFn: () => api<ApiKey[]>(`/api/orgs/${org.id}/keys`) })
  const revoke = useMutation({ mutationFn: (id: string) => del(`/api/keys/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['keys', org.id] }) })

  return (
    <Page>
      <PageHeader
        title={t('nav.keys')}
        subtitle={t('keys.subtitle')}
        actions={
          <Button variant="primary" icon={<Plus size={16} />} onClick={() => setCreating(true)}>
            {t('keys.new')}
          </Button>
        }
      />
      <ErrorText error={revoke.error} />
      <Panel className="mt-6">
        {keys.data?.length === 0 ? (
          <Empty icon={<KeyRound size={26} />} title={t('keys.none')}>{t('keys.noneBody')}</Empty>
        ) : (
          <Table>
            <thead>
              <tr>
                <Th>{t('col.name')}</Th>
                <Th className="w-[150px]">{t('col.key')}</Th>
                <Th className="w-[120px]">{t('col.scope')}</Th>
                <Th className="w-[120px]">{t('col.owner')}</Th>
                <Th className="w-[100px]">{t('col.created')}</Th>
                <Th className="w-[100px]">{t('col.lastUsed')}</Th>
                <Th className="w-[50px]" />
              </tr>
            </thead>
            <tbody>
              {keys.data?.map((k) => (
                <tr key={k.id}>
                  <Td className="truncate">
                    {k.name}
                    {k.expires_at && <span className="ml-2 font-mono text-[11px] text-fg-3">{t('keys.expires', { when: clock(k.expires_at) })}</span>}
                  </Td>
                  <Td className="font-mono text-[12.5px] text-fg-2">{k.prefix}…</Td>
                  <Td>
                    {k.scopes.map((s) => (
                      <Tag key={s}>{tr('scope', s)}</Tag>
                    ))}
                  </Td>
                  <Td className="truncate text-fg-2">{k.owner}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{clock(k.created_at)}</Td>
                  <Td className="font-mono text-[12px] text-fg-3">{k.last_used_at ? t('time.ago', { t: ago(k.last_used_at) }) : t('time.never')}</Td>
                  <Td>
                    <button title={t('keys.revoke')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (await askConfirm(t('keys.revokeConfirm', { name: k.name }), t('keys.revoke'))) && revoke.mutate(k.id)}>
                      <Trash2 size={15} />
                    </button>
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
      {creating && <NewKey onClose={() => setCreating(false)} />}
    </Page>
  )
}

function NewKey({ onClose }: { onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [name, setName] = useState('')
  const [scope, setScope] = useState('run')
  const [expires, setExpires] = useState('90')
  const create = useMutation({
    mutationFn: () => post<{ key: string }>(`/api/orgs/${org.id}/keys`, { name, scopes: [scope], expires_in_days: expires ? +expires : null }),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['keys', org.id] }),
  })
  const base = location.origin
  return (
    <Modal
      title={create.data ? t('keys.copyTitle') : t('keys.newTitle')}
      subtitle={create.data ? t('keys.shownOnce') : undefined}
      onClose={onClose}
      width={580}
      footer={
        create.data ? (
          <Button variant="primary" onClick={onClose}>
            {t('common.done')}
          </Button>
        ) : (
          <>
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
              {t('keys.create')}
            </Button>
          </>
        )
      }
    >
      {!create.data ? (
        <>
          <Field label={t('common.name')}>
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="ci-pipeline" autoFocus />
          </Field>
          <Field group label={t('keys.scope')}>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <Choice title={t('scope.run')} sub={t('keys.runSub')} active={scope === 'run'} onClick={() => setScope('run')} />
              <Choice title={t('scope.read')} sub={t('keys.readSub')} active={scope === 'read'} onClick={() => setScope('read')} />
              <Choice title={t('scope.apis')} sub={t('keys.apisSub')} active={scope === 'apis'} onClick={() => setScope('apis')} />
              <Choice title={t('scope.*')} sub={t('keys.fullSub')} active={scope === '*'} onClick={() => setScope('*')} />
            </div>
          </Field>
          <Field label={t('keys.expiresLabel')}>
            <Select
              value={expires}
              onChange={setExpires}
              options={[
                { value: '30', label: t('keys.in30') },
                { value: '90', label: t('keys.in90') },
                { value: '365', label: t('keys.inYear') },
                { value: '', label: t('keys.neverOpt') },
              ]}
            />
          </Field>
          <ErrorText error={create.error} />
        </>
      ) : (
        <>
          <Copyable value={create.data.key} />
          <Field group label={t('keys.startTask')}>
            <Copyable value={`curl -X POST ${base}/api/agents/AGENT_ID/tasks -H 'Authorization: Bearer ${create.data.key}' -H 'content-type: application/json' -d '${JSON.stringify({ prompt: t('keys.examplePrompt') })}'`} />
          </Field>
          <Field group label={t('keys.getResult')}>
            <Copyable value={`curl ${base}/api/sessions/SESSION_ID -H 'Authorization: Bearer ${create.data.key}'`} />
          </Field>
        </>
      )}
    </Modal>
  )
}
