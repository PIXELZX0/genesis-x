import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { api, patch, post, type MailDomain, type MailHost, type MailHostKind } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { Button, ErrorText, Field, Input, Modal, Segmented, Select, Textarea } from './ui'

export const KINDS: { id: MailHostKind; label: string }[] = [
  { id: 'mailcow', label: 'Mailcow' },
  { id: 'mailu', label: 'Mailu' },
]
export const kindLabel = (k: MailHostKind) => KINDS.find((x) => x.id === k)?.label ?? k

export const hostsKey = (org: string) => ['mail-hosts', org]

export function useMailHosts() {
  const { org } = useOrg()
  return useQuery({ queryKey: hostsKey(org.id), queryFn: () => api<MailHost[]>(`/api/orgs/${org.id}/mail-hosts`) })
}

/** Connect a mail host, or change one; a blank key keeps the saved one. */
export function ConnectHostModal({ host, onClose }: { host?: MailHost; onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [name, setName] = useState(host?.name ?? '')
  const [kind, setKind] = useState<MailHostKind>(host?.kind ?? 'mailcow')
  const [url, setUrl] = useState(host?.url ?? '')
  const [key, setKey] = useState('')
  const [smtp, setSmtp] = useState(host?.smtp_host ?? '')
  const [port, setPort] = useState(String(host?.smtp_port ?? 587))
  const save = useMutation({
    mutationFn: () => {
      const body = { name: name.trim(), kind, url: url.trim(), api_key: key.trim() || undefined, smtp_host: smtp.trim() || undefined, smtp_port: Number(port) || 587 }
      return host ? patch(`/api/mail-hosts/${host.id}`, body) : post(`/api/orgs/${org.id}/mail-hosts`, body)
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: hostsKey(org.id) })
      qc.invalidateQueries({ queryKey: ['mail-domains'] })
      onClose()
    },
  })
  let urlHost = ''
  try {
    urlHost = new URL(url.includes('://') ? url : `https://${url}`).hostname
  } catch {
    /* not a URL yet */
  }
  return (
    <Modal
      title={host ? t('email.edit', { name: host.name }) : t('mailhost.connect')}
      subtitle={t('mailhost.connectSub')}
      width={600}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || !url.trim() || (!host && !key.trim()) || save.isPending} onClick={() => save.mutate()}>
            {save.isPending ? t('mailhost.checking') : host ? t('common.save') : t('mailhost.connectBtn')}
          </Button>
        </>
      }
    >
      <Field label={t('common.name')}>
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="Acme mail" autoFocus />
      </Field>
      <Field group label={t('mailhost.kind')} hint={t('mailhost.kindHint')}>
        <Segmented value={kind} onChange={setKind} options={KINDS} />
      </Field>
      <Field label="URL">
        <Input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://mail.example.com" />
      </Field>
      <Field label={t('mailhost.apiKey')} hint={kind === 'mailu' ? t('mailhost.keyMailu') : t('mailhost.keyMailcow')}>
        <Input type="password" value={key} onChange={(e) => setKey(e.target.value)} placeholder={host ? t('smtp.passwordKeep') : ''} autoComplete="off" className="font-mono" />
      </Field>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[minmax(0,1fr)_120px]">
        <Field label={t('mailhost.smtpHost')}>
          <Input value={smtp} onChange={(e) => setSmtp(e.target.value)} placeholder={urlHost || 'mail.example.com'} className="font-mono" />
        </Field>
        <Field label={t('mailhost.smtpPort')}>
          <Input value={port} onChange={(e) => setPort(e.target.value.replace(/\D/g, ''))} inputMode="numeric" className="font-mono" />
        </Field>
      </div>
      <p className="-mt-2 text-[12px] text-fg-3">{t('mailhost.smtpHint')}</p>
      <ErrorText error={save.error} />
    </Modal>
  )
}

/** Create a mailbox on a mail host; Genesis X adds it as a mail server and reports its id. */
export function NewMailboxModal({ host: fixed, initial, onClose, onCreated }: { host?: MailHost; initial?: { local: string; display: string; name: string }; onClose: () => void; onCreated?: (id: string) => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const hosts = useMailHosts()
  const [hostId, setHostId] = useState(fixed?.id ?? '')
  const host = fixed ?? hosts.data?.find((h) => h.id === hostId) ?? hosts.data?.[0]
  const domains = useQuery({ queryKey: ['mail-domains', host?.id], queryFn: () => api<MailDomain[]>(`/api/mail-hosts/${host!.id}/domains`), enabled: !!host, retry: false })
  const active = domains.data?.filter((d) => d.active) ?? []
  const [local, setLocal] = useState(initial?.local ?? '')
  const [domain, setDomain] = useState('')
  const [display, setDisplay] = useState(initial?.display ?? '')
  const [quota, setQuota] = useState('1024')
  const [name, setName] = useState(initial?.name ?? '')
  const [allowed, setAllowed] = useState('')
  const picked = active.some((d) => d.domain === domain) ? domain : active[0]?.domain ?? ''
  const create = useMutation({
    mutationFn: () =>
      post<{ id: string; name: string; address: string }>(`/api/mail-hosts/${host!.id}/mailboxes`, {
        local_part: local.trim(),
        domain: picked,
        display_name: display.trim() || undefined,
        quota_mb: Number(quota) || 0,
        name: name.trim() || undefined,
        allowed_recipients: allowed.split(/[\n,]/).map((s) => s.trim()).filter(Boolean),
      }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['mail-servers', org.id] })
      qc.invalidateQueries({ queryKey: hostsKey(org.id) })
      onCreated?.(r.id)
      onClose()
    },
  })
  return (
    <Modal
      title={host ? t('mailhost.newMailboxIn', { name: host.name }) : t('mailhost.newMailbox')}
      subtitle={host ? t('mailhost.newMailboxSub', { name: host.name, kind: kindLabel(host.kind) }) : undefined}
      width={600}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!host || !local.trim() || !picked || quota === '' || create.isPending} onClick={() => create.mutate()}>
            {create.isPending ? t('mailhost.creating') : t('mailhost.create')}
          </Button>
        </>
      }
    >
      {!fixed && (hosts.data?.length ?? 0) > 1 && (
        <Field label={t('mailhost.host')}>
          <Select value={host?.id ?? ''} onChange={(e) => setHostId(e.target.value)}>
            {hosts.data?.map((h) => (
              <option key={h.id} value={h.id}>
                {h.name} · {kindLabel(h.kind)}
              </option>
            ))}
          </Select>
        </Field>
      )}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-[minmax(0,1fr)_220px]">
        <Field label={t('mailhost.address')}>
          <Input value={local} onChange={(e) => setLocal(e.target.value)} placeholder="billing" className="font-mono" autoFocus />
        </Field>
        <Field label={t('mailhost.domain')}>
          <Select value={picked} onChange={(e) => setDomain(e.target.value)} disabled={!active.length} className="font-mono">
            {active.length === 0 && <option value="">{domains.isLoading ? '…' : t('mailhost.noDomains')}</option>}
            {active.map((d) => (
              <option key={d.domain} value={d.domain}>
                @{d.domain}
              </option>
            ))}
          </Select>
        </Field>
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('mailhost.displayName')}>
          <Input value={display} onChange={(e) => setDisplay(e.target.value)} placeholder="Billing agent" />
        </Field>
        <Field label={t('mailhost.quota')} hint={t('mailhost.quotaHint')}>
          <Input value={quota} onChange={(e) => setQuota(e.target.value.replace(/\D/g, ''))} inputMode="numeric" />
        </Field>
      </div>
      <Field label={t('mailhost.serverName')} hint={t('mailhost.serverNameHint')}>
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={local.trim().toLowerCase() || 'billing'} />
      </Field>
      <Field label={t('email.allowed')} hint={t('email.allowedHint')}>
        <Textarea value={allowed} onChange={(e) => setAllowed(e.target.value)} placeholder={'example.com\nboss@partner.io'} className="min-h-[64px] font-mono text-[13px]" />
      </Field>
      <ErrorText error={domains.error ?? create.error} />
    </Modal>
  )
}
