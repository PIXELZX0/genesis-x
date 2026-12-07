import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Plus, Trash2, UserPlus } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, put, type Member, type Team } from '../api'
import { Page } from '../components/Page'
import { Button, ErrorText, Field, Input, Modal, PageHeader, Panel, Select, Tag, Td, Th } from '../components/ui'
import { useOrg } from '../ctx'
import { ago } from '../format'

export default function Members() {
  const { org, me, isAdmin } = useOrg()
  const qc = useQueryClient()
  const [inviting, setInviting] = useState(false)
  const [newTeam, setNewTeam] = useState(false)
  const members = useQuery({ queryKey: ['members', org.id], queryFn: () => api<Member[]>(`/api/orgs/${org.id}/members`) })
  const teams = useQuery({ queryKey: ['teams', org.id], queryFn: () => api<Team[]>(`/api/orgs/${org.id}/teams`) })
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['members', org.id] })
    qc.invalidateQueries({ queryKey: ['teams', org.id] })
    qc.invalidateQueries({ queryKey: ['me'] })
  }
  const setRole = useMutation({ mutationFn: ({ user, role }: { user: string; role: string }) => put(`/api/orgs/${org.id}/members/${user}`, { role }), onSuccess: refresh })
  const remove = useMutation({ mutationFn: (user: string) => del(`/api/orgs/${org.id}/members/${user}`), onSuccess: refresh })
  const setTeamMember = useMutation({ mutationFn: ({ team, user, role }: { team: string; user: string; role: string }) => put(`/api/orgs/${org.id}/teams/${team}/members/${user}`, { role }), onSuccess: refresh })
  const removeTeamMember = useMutation({ mutationFn: ({ team, user }: { team: string; user: string }) => del(`/api/orgs/${org.id}/teams/${team}/members/${user}`), onSuccess: refresh })
  const deleteTeam = useMutation({ mutationFn: (team: string) => del(`/api/orgs/${org.id}/teams/${team}`), onSuccess: refresh })
  const err = setRole.error ?? remove.error ?? setTeamMember.error ?? removeTeamMember.error ?? deleteTeam.error

  return (
    <Page>
      <PageHeader
        title="Members"
        subtitle={`People in ${org.name}. Owners and admins manage everything; team members use their team's agents and VMs.`}
        actions={
          isAdmin && (
            <>
              <Button icon={<Plus size={16} />} onClick={() => setNewTeam(true)}>
                New team
              </Button>
              <Button variant="primary" icon={<UserPlus size={16} />} onClick={() => setInviting(true)}>
                Add member
              </Button>
            </>
          )
        }
      />
      <div className="mt-4">
        <ErrorText error={err} />
      </div>
      <div className="mt-4 grid grid-cols-[1fr_360px] gap-6">
        <Panel>
          <table className="w-full table-fixed">
            <thead>
              <tr>
                <Th>Member</Th>
                <Th className="w-[150px]">Role</Th>
                <Th className="w-[180px]">Teams</Th>
                <Th className="w-[90px]">Active</Th>
                <Th className="w-[50px]" />
              </tr>
            </thead>
            <tbody>
              {members.data?.map((m) => (
                <tr key={m.user_id}>
                  <Td className="h-[56px]">
                    <div className="flex items-center gap-3">
                      <span className="flex size-7 shrink-0 items-center justify-center rounded-full bg-raised text-[12px]">{m.name.slice(0, 1).toUpperCase()}</span>
                      <div className="min-w-0">
                        <div className="truncate">
                          {m.name} {m.user_id === me.id && <span className="text-fg-3">(you)</span>}
                        </div>
                        <div className="truncate text-[12px] text-fg-3">{m.email}</div>
                      </div>
                    </div>
                  </Td>
                  <Td>
                    {isAdmin ? (
                      <Select value={m.role} onChange={(e) => setRole.mutate({ user: m.user_id, role: e.target.value })} className="h-[30px] text-[13px]">
                        <option value="owner" disabled={org.role !== 'owner'}>
                          Owner
                        </option>
                        <option value="admin">Admin</option>
                        <option value="member">Member</option>
                      </Select>
                    ) : (
                      <span className="text-fg-2 capitalize">{m.role}</span>
                    )}
                  </Td>
                  <Td>
                    <span className="flex flex-wrap gap-1">
                      {m.teams.map((t) => (
                        <Tag key={t.id}>
                          {t.name}
                          {t.role === 'maintainer' ? ' ★' : ''}
                        </Tag>
                      ))}
                    </span>
                  </Td>
                  <Td className="font-mono text-[12px] text-fg-3">{m.last_active ? ago(m.last_active) : '—'}</Td>
                  <Td>
                    {(isAdmin || m.user_id === me.id) && (
                      <button title={m.user_id === me.id ? 'Leave organization' : 'Remove'} className="cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(m.user_id === me.id ? 'Leave this organization?' : `Remove ${m.name}?`) && remove.mutate(m.user_id)}>
                        <Trash2 size={15} />
                      </button>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
        <div className="flex flex-col gap-6">
          {teams.data?.length === 0 && (
            <Panel title="Teams" bodyClass="px-4 py-4 text-[13px] text-fg-2">
              No teams. Teams scope agents and VMs to a group and can carry quotas.
            </Panel>
          )}
          {teams.data?.map((t) => {
            const myRole = t.members.find((m) => m.user_id === me.id)?.role
            const canEdit = isAdmin || myRole === 'maintainer'
            const others = members.data?.filter((m) => !t.members.some((x) => x.user_id === m.user_id)) ?? []
            return (
              <Panel
                key={t.id}
                title={t.name}
                action={
                  <span className="flex items-center gap-2 font-mono text-[11px] text-fg-3">
                    {t.vm_count}
                    {t.max_vms != null && `/${t.max_vms}`} VMs · {t.agent_count}
                    {t.max_agents != null && `/${t.max_agents}`} agents
                    {isAdmin && (
                      <button className="cursor-pointer hover:text-err" title="Delete team" onClick={() => confirm(`Delete team ${t.name}? Its agents and VMs become organization-wide.`) && deleteTeam.mutate(t.id)}>
                        <Trash2 size={13} />
                      </button>
                    )}
                  </span>
                }
              >
                {t.members.map((m) => (
                  <div key={m.user_id} className="flex items-center justify-between border-b border-line px-4 py-2 text-[13px]">
                    <span>{m.name}</span>
                    <span className="flex items-center gap-2">
                      {canEdit ? (
                        <Select value={m.role} onChange={(e) => setTeamMember.mutate({ team: t.id, user: m.user_id, role: e.target.value })} className="h-[26px] w-[120px] text-[12px]">
                          <option value="maintainer">Maintainer</option>
                          <option value="member">Member</option>
                        </Select>
                      ) : (
                        <span className="text-fg-2 capitalize">{m.role}</span>
                      )}
                      {canEdit && (
                        <button className="cursor-pointer text-fg-3 hover:text-err" onClick={() => removeTeamMember.mutate({ team: t.id, user: m.user_id })}>
                          <Trash2 size={13} />
                        </button>
                      )}
                    </span>
                  </div>
                ))}
                {canEdit && others.length > 0 && (
                  <div className="px-4 py-2">
                    <Select value="" onChange={(e) => e.target.value && setTeamMember.mutate({ team: t.id, user: e.target.value, role: 'member' })} className="h-[28px] text-[12.5px]">
                      <option value="">Add to team…</option>
                      {others.map((m) => (
                        <option key={m.user_id} value={m.user_id}>
                          {m.name}
                        </option>
                      ))}
                    </Select>
                  </div>
                )}
                {isAdmin && <TeamLimits team={t} onSaved={refresh} />}
              </Panel>
            )
          })}
        </div>
      </div>
      {inviting && <AddMember onClose={() => setInviting(false)} onDone={refresh} />}
      {newTeam && <NewTeam onClose={() => setNewTeam(false)} onDone={refresh} />}
    </Page>
  )
}

function TeamLimits({ team, onSaved }: { team: Team; onSaved: () => void }) {
  const { org } = useOrg()
  const [vms, setVms] = useState(team.max_vms?.toString() ?? '')
  const [agents, setAgents] = useState(team.max_agents?.toString() ?? '')
  const save = useMutation({
    mutationFn: () => patch(`/api/orgs/${org.id}/teams/${team.id}`, vms || agents ? { max_vms: vms ? +vms : null, max_agents: agents ? +agents : null } : { clear_limits: true }),
    onSuccess: onSaved,
  })
  const dirty = vms !== (team.max_vms?.toString() ?? '') || agents !== (team.max_agents?.toString() ?? '')
  return (
    <div className="flex items-end gap-2 border-t border-line px-4 py-3">
      <Field label="Max VMs" className="flex-1">
        <Input value={vms} onChange={(e) => setVms(e.target.value.replace(/\D/g, ''))} placeholder="∞" className="h-[28px]" />
      </Field>
      <Field label="Max agents" className="flex-1">
        <Input value={agents} onChange={(e) => setAgents(e.target.value.replace(/\D/g, ''))} placeholder="∞" className="h-[28px]" />
      </Field>
      <Button size="sm" disabled={!dirty || save.isPending} onClick={() => save.mutate()}>
        Save
      </Button>
    </div>
  )
}

function AddMember({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { org } = useOrg()
  const [email, setEmail] = useState('')
  const [role, setRole] = useState('member')
  const add = useMutation({
    mutationFn: () => post(`/api/orgs/${org.id}/members`, { email, role }),
    onSuccess: () => {
      onDone()
      onClose()
    },
  })
  return (
    <Modal
      title="Add member"
      subtitle="They need a Genesis X account first."
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!email || add.isPending} onClick={() => add.mutate()}>
            Add
          </Button>
        </>
      }
    >
      <Field label="Email">
        <Input type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoFocus />
      </Field>
      <Field label="Role">
        <Select value={role} onChange={(e) => setRole(e.target.value)}>
          <option value="member">Member: uses agents and VMs of their teams</option>
          <option value="admin">Admin: manages the whole organization</option>
          {org.role === 'owner' && <option value="owner">Owner</option>}
        </Select>
      </Field>
      <ErrorText error={add.error} />
    </Modal>
  )
}

function NewTeam({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { org } = useOrg()
  const [name, setName] = useState('')
  const create = useMutation({
    mutationFn: () => post(`/api/orgs/${org.id}/teams`, { name }),
    onSuccess: () => {
      onDone()
      onClose()
    },
  })
  return (
    <Modal
      title="New team"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
            Create team
          </Button>
        </>
      }
    >
      <Field label="Name">
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="Platform" autoFocus />
      </Field>
      <ErrorText error={create.error} />
    </Modal>
  )
}
