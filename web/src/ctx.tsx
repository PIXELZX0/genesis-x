import { useQuery } from '@tanstack/react-query'
import { createContext, useContext, useMemo, useState, type ReactNode } from 'react'
import { api, ApiError, type Me, type Perm } from './api'

interface Ctx {
  me: Me
  org: Me['orgs'][number]
  setOrg: (id: string) => void
  /** Whether your role here allows it; the server checks again. */
  can: (p: Perm) => boolean
}

const C = createContext<Ctx | null>(null)

export function useMe() {
  return useQuery({
    queryKey: ['me'],
    queryFn: () => api<Me>('/api/me'),
    retry: (n, e) => !(e instanceof ApiError && e.status === 401) && n < 2,
  })
}

export function OrgProvider({ me, children }: { me: Me; children: ReactNode }) {
  const [orgId, setOrgId] = useState(() => localStorage.getItem('gx.org') ?? '')
  const value = useMemo(() => {
    const org = me.orgs.find((o) => o.id === orgId) ?? me.orgs[0]
    return {
      me,
      org,
      setOrg: (id: string) => {
        localStorage.setItem('gx.org', id)
        setOrgId(id)
      },
      can: (p: Perm) => !!org?.permissions.includes(p),
    }
  }, [me, orgId])
  return <C.Provider value={value}>{children}</C.Provider>
}

export function useOrg() {
  const c = useContext(C)
  if (!c) throw new Error('useOrg outside OrgProvider')
  return c
}
