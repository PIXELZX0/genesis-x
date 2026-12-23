import { useQuery } from '@tanstack/react-query'
import { Shield, User, X } from 'lucide-react'
import { api, type AgentAccess, type Member } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { useRoles } from '../pages/Roles'
import { Panel, Segmented, Select } from './ui'

/** What the server takes for who may use an agent. */
export const accessBody = (a: AgentAccess | null) => a && { user_ids: a.users.map((u) => u.id), role_ids: a.roles.map((r) => r.id) }

/** Who may use an agent: its team, or chosen people and roles. */
export function AgentAccessPanel({ value, onChange, teamId, disabled }: { value: AgentAccess | null; onChange: (a: AgentAccess | null) => void; teamId: string | null; disabled: boolean }) {
  const { org } = useOrg()
  const members = useQuery({ queryKey: ['members', org.id], queryFn: () => api<Member[]>(`/api/orgs/${org.id}/members`), enabled: !!value && !disabled })
  const roles = useRoles()
  const own = roles.data?.roles.filter((r) => !r.builtin && !value?.roles.some((x) => x.id === r.id)) ?? []
  // Owners and admins can use every agent, so listing them would say nothing.
  const people = members.data?.filter((m) => m.role === 'member' && !value?.users.some((x) => x.id === m.user_id)) ?? []
  const team = org.teams.find((x) => x.id === teamId)?.name
  const all = teamId ? (team ? t('access.team', { team }) : t('access.teamAnon')) : t('access.everyone')
  const add = (v: string) => {
    if (!value || !v) return
    const [kind, id] = v.split(':')
    if (kind === 'role') {
      const r = own.find((x) => x.id === id)
      if (r) onChange({ ...value, roles: [...value.roles, { id, name: r.name }] })
    } else {
      const m = people.find((x) => x.user_id === id)
      if (m) onChange({ ...value, users: [...value.users, { id, name: m.name }] })
    }
  }
  const rows = value ? [...value.roles.map((r) => ({ ...r, kind: 'roles' as const })), ...value.users.map((u) => ({ ...u, kind: 'users' as const }))] : []
  return (
    <Panel title={t('access.title')}>
      <div className="flex flex-col gap-3 px-4 py-3">
        {!disabled && (
          <Segmented
            label={t('access.title')}
            className="self-start"
            value={value ? 'chosen' : 'all'}
            onChange={(v) => onChange(v === 'all' ? null : (value ?? { users: [], roles: [] }))}
            options={[
              { id: 'all', label: all },
              { id: 'chosen', label: t('access.chosen') },
            ]}
          />
        )}
        {disabled && !value && <p className="text-[13.5px]">{all}</p>}
        {rows.length > 0 && (
          <div className="flex flex-wrap gap-1.5">
            {rows.map((x) => (
              <span key={x.kind + x.id} className="inline-flex h-[28px] items-center gap-1.5 rounded-[4px] border border-line-strong px-2 text-[13px]">
                {x.kind === 'roles' ? <Shield size={13} className="text-fg-3" aria-label={t('access.role')} /> : <User size={13} className="text-fg-3" aria-label={t('access.person')} />}
                {x.name}
                {!disabled && value && (
                  <button type="button" aria-label={t('access.remove', { name: x.name })} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => onChange({ ...value, [x.kind]: value[x.kind].filter((y) => y.id !== x.id) })}>
                    <X size={13} />
                  </button>
                )}
              </span>
            ))}
          </div>
        )}
        {value && !disabled && (
          <Select aria-label={t('access.add')} value="" onChange={(e) => add(e.target.value)} className="text-[13px]">
            <option value="">{t('access.add')}</option>
            {own.length > 0 && (
              <optgroup label={t('roles.title')}>
                {own.map((r) => (
                  <option key={r.id} value={`role:${r.id}`}>
                    {r.name}
                  </option>
                ))}
              </optgroup>
            )}
            {people.length > 0 && (
              <optgroup label={t('nav.members')}>
                {people.map((m) => (
                  <option key={m.user_id} value={`user:${m.user_id}`}>
                    {m.name} · {m.email}
                  </option>
                ))}
              </optgroup>
            )}
          </Select>
        )}
        {value && <p className="text-[12.5px] leading-relaxed text-fg-3">{t(rows.length ? 'access.hint' : 'access.empty')}</p>}
      </div>
    </Panel>
  )
}
