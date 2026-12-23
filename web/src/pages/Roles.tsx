import { useMutation, useQuery } from '@tanstack/react-query'
import { Pencil, Plus, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, type Perm, type Role, type Roles } from '../api'
import { Button, ErrorText, Field, Input, Modal, Panel, Tag, Toggle } from '../components/ui'
import { useOrg } from '../ctx'
import { t, tr } from '../i18n'

export function useRoles() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['roles', org.id], queryFn: () => api<Roles>(`/api/orgs/${org.id}/roles`) })
}

/** A role's name: the built-in ones in the panel's language. */
export const roleName = (r: Role) => (r.builtin ? tr('role', r.id) : r.name)

/** The permissions as the editor groups them. One the server has and this list does not goes last. */
const GROUPS: { id: string; perms: Perm[] }[] = [
  { id: 'people', perms: ['org.manage', 'members.manage', 'teams.manage', 'audit.view'] },
  { id: 'settings', perms: ['providers.manage', 'email.manage', 'plugins.manage', 'skills.manage', 'keys.create', 'keys.manage'] },
  { id: 'agents', perms: ['agents.create', 'agents.manage'] },
  { id: 'computers', perms: ['computers.create', 'computers.manage'] },
  { id: 'storage', perms: ['storage.create', 'storage.manage'] },
  { id: 'vault', perms: ['vault.create', 'vault.manage'] },
]

const label = (p: Perm) => tr('perm', p)

/** The Members page's Roles tab: what each role allows, and the organization's own to edit. */
export function RolesPanel({ onChange }: { onChange: () => void }) {
  const { org } = useOrg()
  const q = useRoles()
  const [editing, setEditing] = useState<Role | 'new' | null>(null)
  const remove = useMutation({ mutationFn: (id: string) => del(`/api/orgs/${org.id}/roles/${id}`), onSuccess: onChange })
  const edit = q.data?.can_edit
  return (
    <>
      <ErrorText error={q.error ?? remove.error} />
      <Panel
        className="mt-4"
        title={t('roles.title')}
        action={
          edit && (
            <Button size="sm" icon={<Plus size={14} />} onClick={() => setEditing('new')}>
              {t('roles.new')}
            </Button>
          )
        }
      >
        {q.data?.roles.map((r) => (
          <div key={r.id} className="flex items-start gap-4 border-b border-line px-4 py-3.5 last:border-b-0">
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2 text-[14px] font-medium">
                <span className="truncate">{roleName(r)}</span>
                {r.builtin && <Tag>{t('roles.builtin')}</Tag>}
                <span className="font-mono text-[11.5px] font-normal text-fg-3">
                  {t('roles.people', { n: r.member_count })}
                  {r.invite_count > 0 && ` · ${t('roles.invites', { n: r.invite_count })}`}
                </span>
              </div>
              {(r.builtin || r.description) && <p className="mt-0.5 text-[12.5px] leading-relaxed text-fg-2">{r.builtin ? tr('roles.about', r.id) : r.description}</p>}
              <p className="mt-1 text-[12px] leading-relaxed text-fg-3">{r.permissions.length === q.data.permissions.length ? t('roles.everything') : r.permissions.length ? r.permissions.map(label).join(' · ') : t('roles.nothing')}</p>
            </div>
            {edit && !r.builtin && (
              <span className="flex shrink-0 gap-3 pt-0.5">
                <button type="button" title={t('roles.edit')} aria-label={`${r.name}: ${t('roles.edit')}`} className="hit cursor-pointer text-fg-3 hover:text-fg" onClick={() => setEditing(r)}>
                  <Pencil size={15} />
                </button>
                <button type="button" title={t('roles.delete')} aria-label={`${r.name}: ${t('roles.delete')}`} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(t('roles.deleteConfirm', { name: r.name })) && remove.mutate(r.id)}>
                  <Trash2 size={15} />
                </button>
              </span>
            )}
          </div>
        ))}
      </Panel>
      {!edit && q.data && <p className="mt-3 text-[12.5px] text-fg-3">{t('roles.whoEdits')}</p>}
      {editing && q.data && <RoleModal role={editing === 'new' ? null : editing} all={q.data} onClose={() => setEditing(null)} onSaved={onChange} />}
    </>
  )
}

function RoleModal({ role, all, onClose, onSaved }: { role: Role | null; all: Roles; onClose: () => void; onSaved: () => void }) {
  const { org } = useOrg()
  const [name, setName] = useState(role?.name ?? '')
  const [description, setDescription] = useState(role?.description ?? '')
  // A new role starts as a plain member: take away or add from there.
  const [perms, setPerms] = useState<Perm[]>(role?.permissions ?? all.roles.find((r) => r.id === 'member')?.permissions ?? [])
  const save = useMutation({
    mutationFn: () => {
      const body = { name: name.trim(), description: description.trim(), permissions: perms }
      return role ? patch(`/api/orgs/${org.id}/roles/${role.id}`, body) : post(`/api/orgs/${org.id}/roles`, body)
    },
    onSuccess: () => {
      onSaved()
      onClose()
    },
  })
  const known = GROUPS.flatMap((g) => g.perms)
  const other = all.permissions.filter((p) => !known.includes(p))
  const groups = [...GROUPS, ...(other.length ? [{ id: 'other', perms: other }] : [])]
  // Managing all of something includes making it.
  const implied = (p: Perm) => p !== 'keys.create' && p.endsWith('.create') && perms.includes(p.replace('.create', '.manage') as Perm)
  const toggle = (p: Perm, on: boolean) => setPerms((cur) => (on ? [...cur, p] : cur.filter((x) => x !== p)))
  return (
    <Modal
      title={t(role ? 'roles.edit' : 'roles.new')}
      subtitle={role && role.member_count > 0 ? t('roles.editNote', { n: role.member_count }) : undefined}
      onClose={onClose}
      width={620}
      footer={
        <>
          <ErrorText error={save.error} />
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || save.isPending} onClick={() => save.mutate()}>
            {t(role ? 'common.save' : 'roles.create')}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Field label={t('common.name')}>
          <Input autoFocus={!role} maxLength={40} value={name} onChange={(e) => setName(e.target.value)} placeholder={t('roles.namePh')} />
        </Field>
        <Field label={t('roles.description')}>
          <Input maxLength={200} value={description} onChange={(e) => setDescription(e.target.value)} />
        </Field>
      </div>
      {groups.map((g) => (
        <section key={g.id} aria-label={tr('permGroup', g.id)}>
          <h3 className="mb-1.5 text-[13px] font-medium text-fg-2">{tr('permGroup', g.id)}</h3>
          <div className="divide-y divide-line rounded-ui border border-line">
            {g.perms.map((p) => (
              <div key={p} className="flex items-center gap-4 px-3 py-2.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[13.5px]">{label(p)}</div>
                  <div className="text-[12px] leading-relaxed text-fg-3">{tr('permHint', p)}</div>
                </div>
                <Toggle label={label(p)} checked={perms.includes(p) || implied(p)} disabled={implied(p)} onChange={(on) => toggle(p, on)} />
              </div>
            ))}
          </div>
        </section>
      ))}
    </Modal>
  )
}
