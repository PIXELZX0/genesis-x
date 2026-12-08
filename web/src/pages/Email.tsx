import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Info, Mail, Pencil, Plus, Send, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, type MailServer, type MailTest } from '../api'
import { Page } from '../components/Page'
import { SmtpFields, securityLabel, smtpBody, smtpForm, smtpReady, testText } from '../components/SmtpFields'
import { Button, Dot, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Tag, Td, Textarea, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'

/** The organization's mail servers, which agents send email through. */
export default function Email() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [editing, setEditing] = useState<MailServer | 'new' | null>(null)
  const [result, setResult] = useState<{ name: string; r: MailTest } | null>(null)
  const list = useQuery({ queryKey: ['mail-servers', org.id], queryFn: () => api<MailServer[]>(`/api/orgs/${org.id}/mail-servers`) })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/mail-servers/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['mail-servers', org.id] }) })
  const test = useMutation({
    mutationFn: (m: MailServer) => post<MailTest>(`/api/mail-servers/${m.id}/test`),
    onMutate: (m) => setResult({ name: m.name, r: { ok: true } }),
    onSuccess: (r, m) => setResult({ name: m.name, r }),
    onError: (e, m) => setResult({ name: m.name, r: { ok: false, error: (e as Error).message } }),
  })

  return (
    <Page>
      <PageHeader
        title={t('nav.email')}
        subtitle={t('email.subtitle', { org: org.name })}
        actions={
          isAdmin && (
            <Button variant="primary" icon={<Plus size={16} />} onClick={() => setEditing('new')}>
              {t('email.add')}
            </Button>
          )
        }
      />
      <ErrorText error={remove.error} />
      <Panel className="mt-6" title={t('email.servers')} action={list.data && list.data.length > 0 && <span className="font-mono text-[11px] text-fg-3">{list.data.length === 1 ? t('email.countOne') : t('email.count', { n: list.data.length })}</span>}>
        {list.data?.length === 0 ? (
          <Empty icon={<Mail size={26} />} title={t('email.none')}>
            {isAdmin ? t('email.noneBody') : t('email.noneMember')}
          </Empty>
        ) : (
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>{t('col.name')}</Th>
                <Th className="w-[230px]">{t('email.sendsAs')}</Th>
                <Th className="w-[210px]">{t('email.recipients')}</Th>
                <Th className="w-[70px]">{t('col.agents')}</Th>
                <Th className="w-[170px]" />
              </tr>
            </thead>
            <tbody>
              {list.data?.map((m) => (
                <tr key={m.id}>
                  <Td className="h-[60px]">
                    <div className="flex min-w-0 items-center gap-3">
                      <span className="flex size-[30px] shrink-0 items-center justify-center rounded-ui border border-line bg-surface text-fg-2">
                        <Mail size={14} />
                      </span>
                      <div className="min-w-0">
                        <div className="truncate font-medium">{m.name}</div>
                        <div className="truncate font-mono text-[11.5px] text-fg-3">
                          {m.host}:{m.port} · {securityLabel(m.security)}
                        </div>
                      </div>
                    </div>
                  </Td>
                  <Td>
                    <div className="truncate">{m.from_name || '—'}</div>
                    <div className="truncate font-mono text-[11.5px] text-fg-3">{m.from_address}</div>
                  </Td>
                  <Td>
                    {m.allowed_recipients.length === 0 ? (
                      <span className="font-mono text-[12px] text-fg-3">{t('email.anyAddress')}</span>
                    ) : (
                      <span className="flex min-w-0 flex-wrap gap-1">
                        {m.allowed_recipients.slice(0, 2).map((a) => (
                          <Tag key={a} className="max-w-full truncate">
                            {a}
                          </Tag>
                        ))}
                        {m.allowed_recipients.length > 2 && <Tag>+{m.allowed_recipients.length - 2}</Tag>}
                      </span>
                    )}
                  </Td>
                  <Td className="font-mono text-[12.5px]">{m.agent_count}</Td>
                  <Td>
                    {isAdmin && (
                      <span className="flex items-center justify-end gap-3">
                        <Button size="sm" icon={<Send size={12} />} disabled={test.isPending} onClick={() => test.mutate(m)}>
                          {t('email.sendTest')}
                        </Button>
                        <button title={t('common.edit')} className="cursor-pointer text-fg-3 hover:text-fg" onClick={() => setEditing(m)}>
                          <Pencil size={14} />
                        </button>
                        <button title={t('common.delete')} className="cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(t('email.deleteConfirm', { name: m.name, n: m.agent_count })) && remove.mutate(m.id)}>
                          <Trash2 size={15} />
                        </button>
                      </span>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {result && (
          <div className="flex items-center gap-2 border-t border-line px-4 py-3 text-[12.5px] text-fg-2">
            {test.isPending ? (
              <span className="text-fg-3">{t('email.testing', { name: result.name })}</span>
            ) : (
              <>
                <Dot status={result.r.ok ? 'online' : 'error'} />
                <span className={result.r.ok ? '' : 'text-err'}>
                  {result.name}: {testText(result.r)}
                </span>
              </>
            )}
          </div>
        )}
      </Panel>
      <p className="mt-4 flex items-center gap-2 text-[12.5px] text-fg-3">
        <Info size={14} /> {t('email.note')}
      </p>
      {editing && <MailServerModal server={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
    </Page>
  )
}

function MailServerModal({ server, onClose }: { server: MailServer | null; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [name, setName] = useState(server?.name ?? '')
  const [allowed, setAllowed] = useState(server?.allowed_recipients.join('\n') ?? '')
  const [f, setF] = useState(() => smtpForm(server))
  const save = useMutation({
    mutationFn: () => {
      const body = { name: name.trim(), allowed_recipients: allowed.split(/[\n,]/).map((s) => s.trim()).filter(Boolean), ...smtpBody(f) }
      return server ? patch(`/api/mail-servers/${server.id}`, body) : post(`/api/orgs/${org.id}/mail-servers`, body)
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['mail-servers', org.id] })
      onClose()
    },
  })
  return (
    <Modal
      title={server ? t('email.edit', { name: server.name }) : t('email.add')}
      subtitle={t('email.addSub')}
      width={560}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || !smtpReady(f) || save.isPending} onClick={() => save.mutate()}>
            {server ? t('common.save') : t('email.add')}
          </Button>
        </>
      }
    >
      <Field label={t('common.name')}>
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="ops" autoFocus />
      </Field>
      <SmtpFields f={f} set={setF} hasPassword={server?.has_password} />
      <Field label={t('email.allowed')} hint={t('email.allowedHint')}>
        <Textarea value={allowed} onChange={(e) => setAllowed(e.target.value)} placeholder={'example.com\nboss@partner.io'} className="min-h-[64px] font-mono text-[13px]" />
      </Field>
      <ErrorText error={save.error} />
    </Modal>
  )
}
