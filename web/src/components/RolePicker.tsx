import type { Role } from '../api'
import { t, tr } from '../i18n'
import { isBuiltin, roleName } from '../roles'
import { cx, Tick } from './ui'

/** The picks after ticking or clearing `id`. Owner and admin stand alone: they allow everything already. */
export function toggleRole(picked: string[], id: string): string[] {
  if (picked.includes(id)) return picked.filter((x) => x !== id)
  if (id === 'owner' || id === 'admin') return [id]
  return [...picked.filter((x) => x !== 'owner' && x !== 'admin'), id]
}

/** Ticks one or more roles. Those stronger than your own show, but are not yours to give. */
export function RolePicker({ roles, picked, onChange }: { roles: Role[]; picked: string[]; onChange: (ids: string[]) => void }) {
  return (
    <div role="group" aria-label={t('members.role')} className="max-h-[340px] divide-y divide-line overflow-y-auto rounded-ui border border-line">
      {roles.map((r) => {
        const on = picked.includes(r.id)
        const off = !r.assignable && !on
        const about = r.builtin ? tr('roles.about', r.id) : r.description || r.permissions.map((p) => tr('perm', p)).join(' · ') || t('roles.nothing')
        return (
          <button key={r.id} type="button" role="checkbox" aria-checked={on} aria-label={roleName(r)} disabled={off} onClick={() => onChange(toggleRole(picked, r.id))} className={cx('flex w-full items-start gap-3 px-3 py-2.5 text-left', off ? 'opacity-40' : 'cursor-pointer hover:bg-raised/60')}>
            <span className="mt-0.5">
              <Tick checked={on} />
            </span>
            <span className="min-w-0 flex-1">
              <span className="block text-[13.5px]">{roleName(r)}</span>
              <span className="block text-[12px] leading-relaxed text-fg-3">{off ? t('roles.stronger') : about}</span>
            </span>
          </button>
        )
      })}
    </div>
  )
}

/** What the ticked roles come to, for the line under the list. */
export function rolesHint(picked: string[]) {
  if (picked.length === 0) return t('roles.pickOne')
  if (picked.some((id) => id === 'owner' || id === 'admin')) return undefined
  return picked.length > 1 ? t('roles.addUp') : isBuiltin(picked[0]) ? undefined : t('roles.onlyThis')
}
