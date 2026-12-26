import { useMutation, useQuery } from '@tanstack/react-query'
import { api as get, patch, type InstalledPlugin, type PluginApi, type Vm } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { Select } from './Select'
import { Button, Copyable, ErrorText, Field, Modal, Tag, Toggle, cx } from './ui'

/** A plugin's API needs a computer before it answers. */
export const apiNeedsSetup = (a?: PluginApi | null) => !!a?.needs_computer && !a.vm_id

/** The API a plugin installed for the organization adds: its address, its routes and, for admins, how it runs. */
export function PluginApiModal({ plugin: p, api: a, isAdmin, onChange, onClose }: { plugin: InstalledPlugin; api: PluginApi; isAdmin: boolean; onChange: () => void; onClose: () => void }) {
  const { org } = useOrg()
  const vms = useQuery({ queryKey: ['vms', org.id], queryFn: () => get<Vm[]>(`/api/orgs/${org.id}/vms`), enabled: isAdmin && a.needs_computer })
  const save = useMutation({ mutationFn: (b: { api_vm?: string | null; api_public?: boolean }) => patch(`/api/org-plugins/${p.id}`, b), onSuccess: onChange })
  const publicRoutes = a.routes.filter((r) => r.access === 'public')
  const open = publicRoutes.filter((r) => r.open)
  return (
    <Modal
      title={t('pluginApi.title', { name: p.name })}
      subtitle={a.description ?? undefined}
      width={560}
      onClose={onClose}
      footer={
        <Button variant="primary" onClick={onClose}>
          {t('common.done')}
        </Button>
      }
    >
      <Field group label={t('pluginApi.address')} hint={t('pluginApi.addressHint')}>
        <Copyable value={a.base_url ?? ''} />
      </Field>
      {a.needs_computer && isAdmin && (
        <Field label={t('pluginApi.computer')} hint={t('pluginApi.computerHint')}>
          <Select
            value={save.isPending && save.variables.api_vm !== undefined ? (save.variables.api_vm ?? '') : (a.vm_id ?? '')}
            disabled={save.isPending}
            onChange={(v) => save.mutate({ api_vm: v || null })}
            options={[{ value: '', label: t('pluginApi.noComputer') }, ...(vms.data ?? []).map((v) => ({ value: v.id, label: v.name }))]}
          />
        </Field>
      )}
      <Field group label={t('pluginApi.routes')}>
        <div className="max-h-[260px] overflow-y-auto rounded-ui border border-line">
          {a.routes.map((r) => (
            <div key={`${r.method} ${r.path}`} className="flex items-center gap-3 border-b border-line px-3 py-2.5 last:border-b-0">
              <span className="w-14 shrink-0 font-mono text-[11.5px] text-fg-2">{r.method}</span>
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="font-mono text-[12.5px] break-all">{r.path}</span>
                {r.description && <span className="text-[12px] text-fg-3">{r.description}</span>}
              </span>
              <Tag tone={r.open ? 'warn' : undefined}>{t(r.access === 'admin' ? 'pluginApi.admins' : r.open ? 'pluginApi.public' : 'pluginApi.members')}</Tag>
            </div>
          ))}
        </div>
      </Field>
      {publicRoutes.length > 0 && isAdmin && (
        <div className="flex items-center gap-3 rounded-ui border border-line px-3.5 py-3">
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="text-[13.5px]">{t('pluginApi.open')}</span>
            <span className={cx('text-[12px] leading-[1.4]', open.length ? 'text-warn' : 'text-fg-3')}>
              {t(open.length ? 'pluginApi.openOn' : 'pluginApi.openOff', { routes: (open.length ? open : publicRoutes).map((r) => `${r.method} ${r.path}`).join(', ') })}
            </span>
          </div>
          <Toggle checked={open.length > 0} label={t('pluginApi.open')} disabled={save.isPending} onChange={(on) => save.mutate({ api_public: on })} />
        </div>
      )}
      <ErrorText error={save.error ?? vms.error} />
    </Modal>
  )
}
