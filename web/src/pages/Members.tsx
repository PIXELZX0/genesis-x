import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link2, MailCheck, Pencil, Plus, Trash2, UserPlus, X } from 'lucide-react'
import { useState } from 'react'
import { api, del, patch, post, put, type Invite, type Member, type Team } from '../api'
import { Page } from '../components/Page'
import { RolePicker, rolesHint } from '../components/RolePicker'
import { Button, Copyable, ErrorText, Field, Input, Modal, PageHeader, Panel, Select, Tabs, Tag, Td, Th, Table } from '../components/ui'
import { useOrg } from '../ctx'
import { ago, until } from '../format'
import { t, tr } from '../i18n'
import { roleNames } from '../roles'
import { RolesPanel, useRoles } from './Roles'

export default function Members() {
  const { org, me, can } = useOrg()
  const canMembers = can('members.manage')
  const canTeams = can('teams.manage')
  const [tab, setTab] = useState<'members' | 'roles'>('members')
  const [changing, setChanging] = useState<Member | null>(null)
  const qc = useQueryClient()
  const [inviting, setInviting] = useState(false)
  const [newTeam, setNewTeam] = useState(false)
  const [renaming, setRenaming] = useState(false)
  const members = useQuery({ queryKey: ['members', org.id], queryFn: () => api<Member[]>(`/api/orgs/${org.id}/members`) })
  const teams = useQuery({ queryKey: ['teams', org.id], queryFn: () => api<Team[]>(`/api/orgs/${org.id}/teams`) })
  const invites = useQuery({ queryKey: ['invites', org.id], queryFn: () => api<Invite[]>(`/api/orgs/${org.id}/invites`), enabled: canMembers })
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['members', org.id] })
    qc.invalidateQueries({ queryKey: ['invites', org.id] })
    qc.invalidateQueries({ queryKey: ['teams', org.id] })
    qc.invalidateQueries({ queryKey: ['roles', org.id] })
    qc.invalidateQueries({ queryKey: ['me'] })
  }
  const remove = useMutation({ mutationFn: (user: string) => del(`/api/orgs/${org.id}/members/${user}`), onSuccess: refresh })
  const setTeamMember = useMutation({ mutationFn: ({ team, user, role }: { team: string; user: string; role: string }) => put(`/api/orgs/${org.id}/teams/${team}/members/${user}`, { role }), onSuccess: refresh })
  const removeTeamMember = useMutation({ mutationFn: ({ team, user }: { team: string; user: string }) => del(`/api/orgs/${org.id}/teams/${team}/members/${user}`), onSuccess: refresh })
  const deleteTeam = useMutation({ mutationFn: (team: string) => del(`/api/orgs/${org.id}/teams/${team}`), onSuccess: refresh })
  const uninvite = useMutation({ mutationFn: (id: string) => del(`/api/orgs/${org.id}/invites/${id}`), onSuccess: refresh })
  const err = remove.error ?? setTeamMember.error ?? removeTeamMember.error ?? deleteTeam.error ?? uninvite.error

  return (
    <Page>
      <PageHeader
        title={t('nav.members')}
        subtitle={t('members.subtitle', { org: org.name })}
        actions={
          <>
            {can('org.manage') && (
              <Button icon={<Pencil size={16} />} onClick={() => setRenaming(true)}>
                {t('members.renameOrg')}
              </Button>
            )}
            {canTeams && (
              <Button icon={<Plus size={16} />} onClick={() => setNewTeam(true)}>
                {t('members.newTeam')}
              </Button>
            )}
            {canMembers && (
              <Button variant="primary" icon={<UserPlus size={16} />} onClick={() => setInviting(true)}>
                {t('members.add')}
              </Button>
            )}
          </>
        }
      />
      <div className="mt-5">
        <Tabs
          tabs={[
            { id: 'members', label: t('nav.members') },
            { id: 'roles', label: t('roles.title') },
          ]}
          value={tab}
          onChange={setTab}
        />
      </div>
      {tab === 'roles' && <RolesPanel onChange={refresh} />}
      <div className="mt-4">
        <ErrorText error={err} />
      </div>
      {tab === 'members' && <div className="mt-4 grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_360px] gap-6">
        <Panel>
          <Table>
            <thead>
              <tr>
                <Th>{t('col.member')}</Th>
                <Th className="w-[200px]">{t('col.role')}</Th>
                <Th className="w-[150px]">{t('col.teams')}</Th>
                <Th className="w-[90px]">{t('col.active')}</Th>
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
                          {m.name} {m.user_id === me.id && <span className="text-fg-3">{t('members.you')}</span>}
                        </div>
                        <div className="truncate text-[12px] text-fg-3">{m.email}</div>
                      </div>
                    </div>
                  </Td>
                  <Td>
                    {m.can_change ? (
                      <button type="button" title={t('members.changeRoles')} aria-label={`${m.name}: ${t('members.changeRoles')} (${roleNames(m.roles)})`} onClick={() => setChanging(m)} className="group flex max-w-full cursor-pointer items-center gap-1.5 py-1 text-left hover:text-fg">
                        <span className="line-clamp-2">{roleNames(m.roles)}</span>
                        <Pencil size={12} className="shrink-0 text-fg-3 group-hover:text-fg" />
                      </button>
                    ) : (
                      <span className="line-clamp-2 text-fg-2">{roleNames(m.roles)}</span>
                    )}
                  </Td>
                  <Td>
                    <span className="flex flex-wrap gap-1">
                      {m.teams.map((tm) => (
                        <Tag key={tm.id}>
                          {tm.name}
                          {tm.role === 'maintainer' ? ' ★' : ''}
                        </Tag>
                      ))}
                    </span>
                  </Td>
                  <Td className="font-mono text-[12px] text-fg-3">{m.last_active ? ago(m.last_active) : '—'}</Td>
                  <Td>
                    {(m.can_change || m.user_id === me.id) && (
                      <button title={m.user_id === me.id ? t('members.leave') : t('members.remove')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(m.user_id === me.id ? t('members.leaveConfirm') : t('members.removeConfirm', { name: m.name })) && remove.mutate(m.user_id)}>
                        <Trash2 size={15} />
                      </button>
                    )}
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        </Panel>
        <div className="flex flex-col gap-6">
          {invites.data && invites.data.length > 0 && (
            <Panel title={t('members.invites')} action={<span className="font-mono text-[11px] text-fg-3">{invites.data.length}</span>}>
              {invites.data.map((i) => (
                <div key={i.id} className="flex items-center gap-3 border-b border-line px-4 py-3 last:border-b-0">
                  <MailCheck size={15} className="shrink-0 text-fg-3" />
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-[13.5px]">{i.email}</div>
                    <div className="truncate text-[12px] text-fg-3">
                      {roleNames(i.roles)} · {i.expired ? t('members.inviteExpired') : t('members.inviteExpires', { in: until(i.expires_at) })}
                    </div>
                  </div>
                  <button title={t('members.uninvite')} className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => confirm(t('members.uninviteConfirm', { email: i.email })) && uninvite.mutate(i.id)}>
                    <X size={15} />
                  </button>
                </div>
              ))}
            </Panel>
          )}
          {teams.data?.length === 0 && (
            <Panel title={t('members.teams')} bodyClass="px-4 py-4 text-[13px] text-fg-2">
              {t('members.noTeams')}
            </Panel>
          )}
          {teams.data?.map((tm) => {
            const myRole = tm.members.find((m) => m.user_id === me.id)?.role
            const canEdit = canTeams || myRole === 'maintainer'
            const others = members.data?.filter((m) => !tm.members.some((x) => x.user_id === m.user_id)) ?? []
            return (
              <Panel
                key={tm.id}
                title={tm.name}
                action={
                  <span className="flex items-center gap-2 font-mono text-[11px] text-fg-3">
                    {t('members.teamCounts', {
                      vms: tm.max_vms != null ? `${tm.vm_count}/${tm.max_vms}` : tm.vm_count,
                      agents: tm.max_agents != null ? `${tm.agent_count}/${tm.max_agents}` : tm.agent_count,
                    })}
                    {canTeams && (
                      <button className="cursor-pointer hover:text-err" title={t('members.deleteTeam')} onClick={() => confirm(t('members.deleteTeamConfirm', { name: tm.name })) && deleteTeam.mutate(tm.id)}>
                        <Trash2 size={13} />
                      </button>
                    )}
                  </span>
                }
              >
                {tm.members.map((m) => (
                  <div key={m.user_id} className="flex items-center justify-between border-b border-line px-4 py-2 text-[13px]">
                    <span>{m.name}</span>
                    <span className="flex items-center gap-2">
                      {canEdit ? (
                        <Select value={m.role} onChange={(e) => setTeamMember.mutate({ team: tm.id, user: m.user_id, role: e.target.value })} className="h-[26px] w-[120px] text-[12px]">
                          <option value="maintainer">{t('roleOpt.maintainer')}</option>
                          <option value="member">{t('roleOpt.member')}</option>
                        </Select>
                      ) : (
                        <span className="text-fg-2 capitalize">{tr('role', m.role)}</span>
                      )}
                      {canEdit && (
                        <button className="hit cursor-pointer text-fg-3 hover:text-err" onClick={() => removeTeamMember.mutate({ team: tm.id, user: m.user_id })}>
                          <Trash2 size={13} />
                        </button>
                      )}
                    </span>
                  </div>
                ))}
                {canEdit && others.length > 0 && (
                  <div className="px-4 py-2">
                    <Select aria-label={`${tm.name}: ${t('members.addToTeam')}`} value="" onChange={(e) => e.target.value && setTeamMember.mutate({ team: tm.id, user: e.target.value, role: 'member' })} className="h-[28px] text-[12.5px]">
                      <option value="">{t('members.addToTeam')}</option>
                      {others.map((m) => (
                        <option key={m.user_id} value={m.user_id}>
                          {m.name}
                        </option>
                      ))}
                    </Select>
                  </div>
                )}
                {canTeams && <TeamLimits team={tm} onSaved={refresh} />}
              </Panel>
            )
          })}
        </div>
      </div>}
      {inviting && <AddMember onClose={() => setInviting(false)} onDone={refresh} />}
      {changing && <MemberRoles member={changing} onClose={() => setChanging(null)} onDone={refresh} />}
      {renaming && <RenameOrg onClose={() => setRenaming(false)} />}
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
      <Field label={t('members.maxVms')} className="flex-1">
        <Input value={vms} onChange={(e) => setVms(e.target.value.replace(/\D/g, ''))} placeholder="∞" className="h-[28px]" />
      </Field>
      <Field label={t('members.maxAgents')} className="flex-1">
        <Input value={agents} onChange={(e) => setAgents(e.target.value.replace(/\D/g, ''))} placeholder="∞" className="h-[28px]" />
      </Field>
      <Button size="sm" disabled={!dirty || save.isPending} onClick={() => save.mutate()}>
        {t('common.save')}
      </Button>
    </div>
  )
}

function AddMember({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
  const { org } = useOrg()
  const roles = useRoles().data?.roles ?? []
  const [email, setEmail] = useState('')
  const [chosen, setRoles] = useState<string[] | null>(null)
  // A plain member, unless your own role cannot give that one.
  const usual = roles.find((r) => r.id === 'member' && r.assignable) ?? roles.find((r) => r.assignable)
  const picked = chosen ?? (usual ? [usual.id] : [])
  const [invited, setInvited] = useState<{ email: string; mailed: boolean; link: string } | null>(null)
  const add = useMutation({
    mutationFn: () => post<{ invited?: boolean; email?: string; mailed?: boolean; path?: string }>(`/api/orgs/${org.id}/members`, { email, roles: picked }),
    onSuccess: (r) => {
      onDone()
      // The panel's own address: GX_PUBLIC_URL may be unset when nobody mails links.
      if (r.invited) setInvited({ email: r.email ?? email, mailed: !!r.mailed, link: `${window.location.origin}${r.path ?? ''}` })
      else onClose()
    },
  })
  if (invited) {
    const Icon = invited.mailed ? MailCheck : Link2
    return (
      <Modal title={t(invited.mailed ? 'members.invited' : 'members.inviteLink')} onClose={onClose} footer={<Button variant="primary" onClick={onClose}>{t('common.done')}</Button>}>
        <div className="flex gap-3 text-[13.5px] leading-relaxed text-fg-2">
          <Icon size={18} className="mt-0.5 shrink-0 text-ok" />
          <span>{t(invited.mailed ? 'members.invitedBody' : 'members.inviteLinkBody', { email: invited.email, role: roleNames(roles.filter((r) => picked.includes(r.id))) })}</span>
        </div>
        <Field group label={t('members.inviteLinkLabel')} hint={t(invited.mailed ? 'members.inviteLinkHintMailed' : 'members.inviteLinkHint')}>
          <Copyable value={invited.link} />
        </Field>
      </Modal>
    )
  }
  return (
    <Modal
      title={t('members.add')}
      subtitle={t('members.needAccount')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!email || !picked.length || add.isPending} onClick={() => add.mutate()}>
            {t('common.add')}
          </Button>
        </>
      }
    >
      <Field label={t('login.email')}>
        <Input type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoFocus />
      </Field>
      <Field group label={t('members.role')} hint={rolesHint(picked)}>
        <RolePicker roles={roles} picked={picked} onChange={setRoles} />
      </Field>
      <ErrorText error={add.error} />
    </Modal>
  )
}

/** Gives a member one or more roles. */
function MemberRoles({ member, onClose, onDone }: { member: Member; onClose: () => void; onDone: () => void }) {
  const { org } = useOrg()
  const roles = useRoles()
  const [picked, setPicked] = useState(member.roles.map((r) => r.id))
  const save = useMutation({
    mutationFn: () => put(`/api/orgs/${org.id}/members/${member.user_id}`, { roles: picked }),
    onSuccess: () => {
      onDone()
      onClose()
    },
  })
  return (
    <Modal
      title={t('members.changeRoles')}
      subtitle={member.name}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!picked.length || save.isPending} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <Field group label={t('members.role')} hint={rolesHint(picked)}>
        <RolePicker roles={roles.data?.roles ?? []} picked={picked} onChange={setPicked} />
      </Field>
      <ErrorText error={roles.error ?? save.error} />
    </Modal>
  )
}

function RenameOrg({ onClose }: { onClose: () => void }) {
  const { org } = useOrg()
  const qc = useQueryClient()
  const [name, setName] = useState(org.name)
  const save = useMutation({
    mutationFn: () => patch(`/api/orgs/${org.id}`, { name: name.trim() }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['me'] })
      onClose()
    },
  })
  const ready = name.trim() !== '' && name.trim() !== org.name && !save.isPending
  return (
    <Modal
      title={t('members.renameOrg')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!ready} onClick={() => save.mutate()}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      <Field label={t('menu.orgNamePrompt')} hint={t('members.renameOrgHint')}>
        <Input autoFocus maxLength={100} value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && ready && save.mutate()} />
      </Field>
      <ErrorText error={save.error} />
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
      title={t('members.newTeam')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={() => create.mutate()}>
            {t('members.createTeam')}
          </Button>
        </>
      }
    >
      <Field label={t('common.name')}>
        <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t('members.teamPh')} autoFocus />
      </Field>
      <ErrorText error={create.error} />
    </Modal>
  )
}
