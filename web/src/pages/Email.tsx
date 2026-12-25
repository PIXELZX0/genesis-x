import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Inbox, Info, Mail, Pencil, Plug, Plus, Send, Server, Trash2, Unplug } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, type MailDomain, type MailHost, type MailServer, type MailTest, type SmtpSecurity } from '../api'
import { ConnectHostModal, hostsKey, NewMailboxModal, useMailHosts } from '../components/MailHosts'
import { Page } from '../components/Page'
import { SmtpFields, securityLabel, smtpBody, smtpForm, smtpReady, testText } from '../components/SmtpFields'
import { askConfirm } from '../components/dialogs'
import { Button, Checkbox, Dot, Empty, ErrorText, Field, Input, Modal, PageHeader, Panel, Segmented, Tag, Td, Textarea, Th, Toggle, Table } from '../components/ui'
import { useOrg } from '../ctx'
import { t } from '../i18n'

/** The organization's mail servers, which agents send email through. */
export default function Email() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [editing, setEditing] = useState<MailServer | 'new' | null>(null)
  const [deleting, setDeleting] = useState<MailServer | null>(null)
  const [connecting, setConnecting] = useState(false)
  const [result, setResult] = useState<{ name: string; r: MailTest; reading?: boolean } | null>(null)
  const list = useQuery({ queryKey: ['mail-servers', org.id], queryFn: () => api<MailServer[]>(`/api/orgs/${org.id}/mail-servers`) })
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/mail-servers/${id}`), onSuccess: () => qc.invalidateQueries({ queryKey: ['mail-servers', org.id] }) })
  const test = useMutation({
    mutationFn: (m: MailServer) => post<MailTest>(`/api/mail-servers/${m.id}/test`),
    onMutate: (m) => setResult({ name: m.name, r: { ok: true } }),
    onSuccess: (r, m) => setResult({ name: m.name, r }),
    onError: (e, m) => setResult({ name: m.name, r: { ok: false, error: (e as Error).message } }),
  })
  const testReading = useMutation({
    mutationFn: (m: MailServer) => post<MailTest>(`/api/mail-servers/${m.id}/test-reading`),
    onMutate: (m) => setResult({ name: m.name, r: { ok: true }, reading: true }),
    onSuccess: (r, m) => setResult({ name: m.name, r, reading: true }),
    onError: (e, m) => setResult({ name: m.name, r: { ok: false, error: (e as Error).message }, reading: true }),
  })
  const testing = test.isPending || testReading.isPending

  return (
    <Page>
      <PageHeader
        title={t('nav.email')}
        subtitle={t('email.subtitle', { org: org.name })}
        actions={
          isAdmin && (
            <>
              <Button icon={<Plug size={15} />} onClick={() => setConnecting(true)}>
                {t('mailhost.connect')}
              </Button>
              <Button variant="primary" icon={<Plus size={16} />} onClick={() => setEditing('new')}>
                {t('email.add')}
              </Button>
            </>
          )
        }
      />
      <ErrorText error={remove.error} />
      <MailHostsPanel />
      <Panel className="mt-6" title={t('email.servers')} action={list.data && list.data.length > 0 && <span className="font-mono text-[11px] text-fg-3">{list.data.length === 1 ? t('email.countOne') : t('email.count', { n: list.data.length })}</span>}>
        {list.data?.length === 0 ? (
          <Empty icon={<Mail size={26} />} title={t('email.none')}>
            {isAdmin ? t('email.noneBody') : t('email.noneMember')}
          </Empty>
        ) : (
          <Table>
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
                          {m.mail_host ? `${m.mail_host.kind} · ${m.host}:${m.port}` : `${m.host}:${m.port} · ${securityLabel(m.security)}`}
                          {m.imap && ` · ${t('email.readsMail')}`}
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
                        <Button size="sm" icon={<Send size={12} />} disabled={testing} onClick={() => test.mutate(m)}>
                          {t('email.sendTest')}
                        </Button>
                        {m.imap && (
                          <button title={t('email.testReading')} disabled={testing} className="hit cursor-pointer text-fg-3 hover:text-fg disabled:opacity-50" onClick={() => testReading.mutate(m)}>
                            <Inbox size={14} />
                          </button>
                        )}
                        <button title={t('common.edit')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => setEditing(m)}>
                          <Pencil size={14} />
                        </button>
                        <button title={t('common.delete')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={async () => (m.mailbox && m.mail_host ? setDeleting(m) : (await askConfirm(t('email.deleteConfirm', { name: m.name, n: m.agent_count }), t('common.delete'))) && remove.mutate(m.id))}>
                          <Trash2 size={15} />
                        </button>
                      </span>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        )}
        {result && (
          <div className="flex items-center gap-2 border-t border-line px-4 py-3 text-[12.5px] text-fg-2">
            {testing ? (
              <span className="text-fg-3">{t(result.reading ? 'email.testingReading' : 'email.testing', { name: result.name })}</span>
            ) : (
              <>
                <Dot status={result.r.ok ? 'online' : 'error'} />
                <span className={result.r.ok ? '' : 'text-err'}>
                  {result.name}: {result.reading && result.r.ok ? t('email.readOk', { n: result.r.folders ?? 0, ms: result.r.latency_ms ?? 0 }) : testText(result.r)}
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
      {connecting && <ConnectHostModal onClose={() => setConnecting(false)} />}
      {deleting && <DeleteHostedServer server={deleting} onClose={() => setDeleting(null)} />}
    </Page>
  )
}

/** Mail hosts: servers Genesis X creates mailboxes on. */
function MailHostsPanel() {
  const { org, isAdmin } = useOrg()
  const qc = useQueryClient()
  const hosts = useMailHosts()
  const [editing, setEditing] = useState<MailHost | null>(null)
  const [creating, setCreating] = useState<MailHost | null>(null)
  const disconnect = useMutation({
    mutationFn: (id: string) => del(`/api/mail-hosts/${id}`),
    onSuccess: () => qc.invalidateQueries({ queryKey: hostsKey(org.id) }),
  })
  if (!hosts.data?.length) return null
  return (
    <Panel className="mt-6" title={t('mailhost.hosts')} action={<span className="font-mono text-[11px] text-fg-3">{t('mailhost.count', { n: hosts.data.length })}</span>}>
      <Table>
        <thead>
          <tr>
            <Th>{t('mailhost.host')}</Th>
            <Th className="w-[230px]">SMTP</Th>
            <Th className="w-[210px]">{t('mailhost.domains')}</Th>
            <Th className="w-[90px]">{t('mailhost.mailboxes')}</Th>
            <Th className="w-[170px]" />
          </tr>
        </thead>
        <tbody>
          {hosts.data.map((h) => (
            <HostRow key={h.id} host={h} admin={isAdmin} onNew={() => setCreating(h)} onEdit={() => setEditing(h)} onDisconnect={async () => (await askConfirm(t('mailhost.disconnectConfirm', { name: h.name }), t('mailhost.disconnect'))) && disconnect.mutate(h.id)} />
          ))}
        </tbody>
      </Table>
      <ErrorText error={disconnect.error} />
      {editing && <ConnectHostModal host={editing} onClose={() => setEditing(null)} />}
      {creating && <NewMailboxModal host={creating} onClose={() => setCreating(null)} />}
    </Panel>
  )
}

function HostRow({ host: h, admin, onNew, onEdit, onDisconnect }: { host: MailHost; admin: boolean; onNew: () => void; onEdit: () => void; onDisconnect: () => void }) {
  const domains = useQuery({ queryKey: ['mail-domains', h.id], queryFn: () => api<MailDomain[]>(`/api/mail-hosts/${h.id}/domains`), enabled: admin, retry: false })
  const active = domains.data?.filter((d) => d.active) ?? []
  return (
    <tr>
      <Td className="h-[60px]">
        <div className="flex min-w-0 items-center gap-3">
          <span className="flex size-[30px] shrink-0 items-center justify-center rounded-ui border border-line bg-surface text-fg-2">
            <Server size={14} />
          </span>
          <div className="min-w-0">
            <div className="truncate font-medium">{h.name}</div>
            <div className="truncate font-mono text-[11.5px] text-fg-3">
              {h.kind} · {h.url}
            </div>
          </div>
        </div>
      </Td>
      <Td>
        <div className="truncate">
          {h.smtp_host}:{h.smtp_port}
        </div>
        <div className="truncate font-mono text-[11.5px] text-fg-3">{securityLabel(h.smtp_security)}</div>
      </Td>
      <Td>
        {domains.isError ? (
          <span className="text-[12px] text-err" title={(domains.error as Error).message}>
            {t('mailhost.unreachable')}
          </span>
        ) : (
          <span className="flex min-w-0 flex-wrap gap-1">
            {active.slice(0, 2).map((d) => (
              <Tag key={d.domain} className="max-w-full truncate">
                {d.domain}
              </Tag>
            ))}
            {active.length > 2 && <Tag>+{active.length - 2}</Tag>}
          </span>
        )}
      </Td>
      <Td className="font-mono text-[12.5px]">{h.mailboxes}</Td>
      <Td>
        {admin && (
          <span className="flex items-center justify-end gap-3">
            <Button size="sm" icon={<Plus size={12} />} onClick={onNew}>
              {t('mailhost.newMailbox')}
            </Button>
            <button title={t('common.edit')} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={onEdit}>
              <Pencil size={14} />
            </button>
            <button title={t('mailhost.disconnect')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={onDisconnect}>
              <Unplug size={15} />
            </button>
          </span>
        )}
      </Td>
    </tr>
  )
}

/** Delete a mail server made on a mail host, and its mailbox too when asked. */
function DeleteHostedServer({ server, onClose }: { server: MailServer; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [mailbox, setMailbox] = useState(false)
  const remove = useMutation({
    mutationFn: () => del(`/api/mail-servers/${server.id}${mailbox ? '?mailbox=true' : ''}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['mail-servers', org.id] })
      qc.invalidateQueries({ queryKey: hostsKey(org.id) })
      onClose()
    },
  })
  return (
    <Modal
      title={t('email.deleteTitle', { name: server.name })}
      width={480}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
            {t('common.delete')}
          </Button>
        </>
      }
    >
      <p className="text-[13px] text-fg-2">{t('email.deleteConfirm', { name: server.name, n: server.agent_count })}</p>
      <label className="flex cursor-pointer items-start gap-3 text-[13px]">
        <span className="pt-[2px]">
          <Checkbox checked={mailbox} label={t('mailhost.deleteMailbox', { address: server.mailbox ?? '', name: server.mail_host?.name ?? '' })} onChange={setMailbox} />
        </span>
        <span>
          {t('mailhost.deleteMailbox', { address: server.mailbox ?? '', name: server.mail_host?.name ?? '' })}
          <span className="mt-1 block text-[12px] text-fg-3">{t('mailhost.deleteMailboxHint')}</span>
        </span>
      </label>
      <ErrorText error={remove.error} />
    </Modal>
  )
}

function MailServerModal({ server, onClose }: { server: MailServer | null; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [name, setName] = useState(server?.name ?? '')
  const [allowed, setAllowed] = useState(server?.allowed_recipients.join('\n') ?? '')
  const [f, setF] = useState(() => smtpForm(server))
  const [reading, setReading] = useState(!!server?.imap)
  const [imap, setImap] = useState(() => ({
    host: server?.imap?.host ?? '',
    port: String(server?.imap?.port ?? 993),
    security: server?.imap?.security ?? ('tls' as SmtpSecurity),
  }))
  const setImapSecurity = (security: SmtpSecurity) => {
    // Follow the usual port of the new mode unless a custom port was typed.
    const usual = (s: SmtpSecurity) => (s === 'tls' ? '993' : '143')
    setImap({ ...imap, security, port: !imap.port || imap.port === usual(imap.security) ? usual(security) : imap.port })
  }
  const save = useMutation({
    mutationFn: () => {
      const body = {
        name: name.trim(),
        allowed_recipients: allowed.split(/[\n,]/).map((s) => s.trim()).filter(Boolean),
        ...smtpBody(f),
        reading,
        ...(reading ? { imap_host: imap.host.trim() || f.host.trim(), imap_port: Number(imap.port) || null, imap_security: imap.security } : {}),
      }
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
      <div className="flex flex-col gap-4 border-t border-line pt-4">
        <label className="flex cursor-pointer items-center gap-3">
          <span className="min-w-0 flex-1">
            <span className="block text-[13px] font-medium">{t('email.reading')}</span>
            <span className="block text-[12px] leading-snug text-fg-3">{t('email.readingSub')}</span>
          </span>
          <Toggle checked={reading} label={t('email.reading')} onChange={setReading} />
        </label>
        {reading && (
          <>
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-[minmax(0,1fr)_120px]">
              <Field label={t('email.imapHost')}>
                <Input mono value={imap.host} onChange={(e) => setImap({ ...imap, host: e.target.value })} placeholder={f.host.trim() || 'imap.example.com'} />
              </Field>
              <Field label={t('smtp.port')}>
                <Input mono inputMode="numeric" value={imap.port} onChange={(e) => setImap({ ...imap, port: e.target.value.replace(/\D/g, '') })} />
              </Field>
            </div>
            <Field group label={t('email.imapSecurity')} hint={t('email.imapSecurityHint')}>
              <Segmented
                className="self-start"
                value={imap.security}
                onChange={setImapSecurity}
                options={[
                  { id: 'tls', label: 'TLS' },
                  { id: 'starttls', label: 'STARTTLS' },
                  { id: 'none', label: t('smtp.none') },
                ]}
              />
            </Field>
          </>
        )}
      </div>
      <ErrorText error={save.error} />
    </Modal>
  )
}
