import type { NamedRole } from './api'
import { tr } from './i18n'

/** The roles every organization has; their id is the role itself. */
export const isBuiltin = (id: string) => id === 'owner' || id === 'admin' || id === 'member'

/** A role's name: the built-in ones in the panel's language, others as typed. */
export function roleName(r: NamedRole) {
  if (!isBuiltin(r.id)) return r.name
  const s = tr('role', r.id)
  return s.charAt(0).toUpperCase() + s.slice(1)
}

/** Someone's roles as one line. */
export const roleNames = (roles: NamedRole[]) => roles.map(roleName).join(', ')
