import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { patch, type Agent, type Harness } from '../api'
import { ErrorText, Panel, Segmented, Toggle, cx } from '../components/ui'
import { t } from '../i18n'
import { useSkills } from './Skills'

export const SKILLS_FORM = 'agent-skills'
type Writes = NonNullable<Harness['skill_writes']>

/** The agent's Skills tab: which library skills it sees, and whether it writes its own. */
export function SkillsTab({ agent }: { agent: Agent }) {
  const qc = useQueryClient()
  const lib = useSkills()
  const [chosen, setChosen] = useState<string[] | undefined>(agent.harness.skills)
  const [writes, setWrites] = useState<Writes>(agent.harness.skill_writes ?? 'off')
  const [learn, setLearn] = useState(agent.harness.skill_review ?? false)
  useEffect(() => {
    setChosen(agent.harness.skills)
    setWrites(agent.harness.skill_writes ?? 'off')
    setLearn(agent.harness.skill_review ?? false)
  }, [agent])
  const save = useMutation({
    mutationFn: () => {
      const h: Harness = { ...agent.harness, skill_writes: writes }
      if (learn) h.skill_review = true
      else delete h.skill_review
      if (chosen) h.skills = chosen
      else delete h.skills
      return patch(`/api/agents/${agent.id}`, { harness: h })
    },
    onSuccess: () => qc.invalidateQueries({ queryKey: ['agent', agent.id] }),
  })
  const ro = !agent.can_manage
  const published = (lib.data?.skills ?? []).filter((s) => s.status === 'active')

  return (
    <form
      id={SKILLS_FORM}
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate()
      }}
    >
      <fieldset disabled={ro} className="contents">
        <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_380px] items-start gap-6">
          <Panel title={t('agentSkills.skills')}>
            <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
              <div>
                <p className="text-[14px]">{t('agentSkills.which')}</p>
                <p className="text-[12.5px] text-fg-3">{t('agentSkills.whichSub')}</p>
              </div>
              <Segmented
                value={chosen ? 'chosen' : 'all'}
                onChange={(v) => setChosen(v === 'all' ? undefined : published.map((s) => s.id))}
                options={[
                  { id: 'all', label: t('agentSkills.all') },
                  { id: 'chosen', label: t('agentSkills.chosen') },
                ]}
              />
            </div>
            {published.length === 0 ? (
              <p className="border-b border-line px-4 py-4 text-[13px] text-fg-3">
                {t('agentSkills.empty')}{' '}
                <Link to="/skills" className="text-fg-2 underline">
                  {t('skills.title')}
                </Link>
              </p>
            ) : (
              published.map((s) => {
                const on = !chosen || chosen.includes(s.id)
                return (
                  <div key={s.id} className="flex items-center gap-4 border-b border-line px-4 py-3">
                    <div className="min-w-0 flex-1">
                      <Link to={`/skills/${s.id}`} className="font-mono text-[13px] hover:underline">
                        {s.name}
                      </Link>
                      <p className="truncate text-[12.5px] text-fg-3">{s.description}</p>
                    </div>
                    <Toggle checked={on} label={s.name} disabled={ro || !chosen} onChange={(v) => setChosen((c) => (v ? [...(c ?? []), s.id] : (c ?? []).filter((x) => x !== s.id)))} />
                  </div>
                )
              })
            )}
            <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('agentSkills.help')}</p>
          </Panel>
          <Panel title={t('agentSkills.writing')}>
            <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
              <div>
                <p className="text-[14px]">{t('agentSkills.mayWrite')}</p>
                <p className="text-[12.5px] text-fg-3">{t('agentSkills.mayWriteSub')}</p>
              </div>
              <Segmented
                value={writes}
                onChange={setWrites}
                options={[
                  { id: 'off', label: t('agentSkills.off') },
                  { id: 'draft', label: t('agentSkills.draft') },
                  { id: 'publish', label: t('agentSkills.publish') },
                ]}
              />
            </div>
            <div className="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
              <div>
                <p className={cx('text-[14px]', writes === 'off' && 'text-fg-3')}>{t('agentSkills.learn')}</p>
                <p className="text-[12.5px] text-fg-3">{writes === 'off' ? t('agentSkills.learnNeedsWrites') : t('agentSkills.learnSub')}</p>
              </div>
              <Toggle checked={learn && writes !== 'off'} label={t('agentSkills.learn')} disabled={ro || writes === 'off'} onChange={setLearn} />
            </div>
            <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('agentSkills.writeHelp')}</p>
          </Panel>
        </div>
      </fieldset>
      <div className="mt-4">
        <ErrorText error={save.error} />
        {save.isSuccess && !save.isPending && <p className="text-[13px] text-ok">{t('agent.saved')}</p>}
      </div>
    </form>
  )
}
