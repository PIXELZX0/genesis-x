import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Plus } from 'lucide-react'
import { useNavigate } from 'react-router-dom'
import { chatProviders, del, ruleProviders, type Provider } from '../api'
import { t } from '../i18n'
import { RulePreview } from '../rules/Preview'
import { useModelRules } from './ModelPicker'
import { askConfirm } from './dialogs'
import { ErrorText, Panel, RowLink, RowMenu, Table, Tag, Td, Th } from './ui'

/** The organization's model rules: named graphs of models agents run on instead of one (pages/RuleEditor). */
export function ModelRules({ providers, isAdmin }: { providers: Provider[]; isAdmin: boolean }) {
  const qc = useQueryClient()
  const rules = useModelRules()
  const nav = useNavigate()
  const remove = useMutation({
    mutationFn: (id: string) => del(`/api/model-rules/${id}`),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['model-rules'] })
      qc.invalidateQueries({ queryKey: ['agents'] })
    },
  })
  const usable = chatProviders(providers)
  if (!rules.data || (rules.data.length === 0 && (!isAdmin || usable.length === 0))) return null

  return (
    <Panel
      className="mt-6"
      title={t('rules.title')}
      action={
        isAdmin && (
          <button type="button" className="hit flex cursor-pointer items-center gap-1.5 text-[12.5px] text-fg-2 hover:text-fg" onClick={() => nav('/providers/rules/new')}>
            <Plus size={13} /> {t('rules.add')}
          </button>
        )
      }
    >
      <ErrorText error={remove.error} />
      {rules.data.length === 0 ? (
        <p className="px-4 py-3 text-[12.5px] leading-relaxed text-fg-3">{t('rules.help')}</p>
      ) : (
        <Table label={t('rules.title')}>
          <thead>
            <tr>
              <Th className="w-[200px]">{t('col.name')}</Th>
              <Th className="w-[250px]">{t('rules.flow')}</Th>
              <Th>{t('col.models')}</Th>
              <Th className="w-[70px]">{t('col.agents')}</Th>
              <Th className="w-[60px]" />
            </tr>
          </thead>
          <tbody>
            {rules.data.map((r) => (
              <tr key={r.id} className="cursor-pointer hover:bg-surface/60" onClick={() => nav(`/providers/rules/${r.id}`)}>
                <Td>
                  <RowLink to={`/providers/rules/${r.id}`} className="block truncate hover:underline">
                    {r.name}
                  </RowLink>
                </Td>
                <Td>
                  <div className="py-2">
                    <RulePreview graph={r.graph} providers={ruleProviders(providers)} />
                  </div>
                </Td>
                <Td>
                  <span className="flex min-w-0 flex-wrap gap-1 py-2">
                    {r.models.map((m, i) => (
                      <Tag key={i} className="max-w-full">
                        <span className="truncate" title={`${m.provider} · ${m.model}`}>
                          {m.model}
                        </span>
                      </Tag>
                    ))}
                    {r.models.length === 0 && <Tag tone="warn">{t('rules.empty')}</Tag>}
                  </span>
                </Td>
                <Td className="font-mono text-[12.5px]">{r.agent_count}</Td>
                <Td>
                  {isAdmin && (
                    <span className="flex justify-end">
                      <RowMenu
                        label={`${r.name}: ${t('common.more')}`}
                        items={[
                          { label: t('common.edit'), onClick: () => nav(`/providers/rules/${r.id}`) },
                          { label: t('common.delete'), danger: true, onClick: async () => (await askConfirm(t('rules.deleteConfirm', { name: r.name }), t('common.delete'))) && remove.mutate(r.id) },
                        ]}
                      />
                    </span>
                  )}
                </Td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </Panel>
  )
}
