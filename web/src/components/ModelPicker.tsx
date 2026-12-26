import { useQuery } from '@tanstack/react-query'
import { api, chatProviders, firstModel, type ModelRule, type Provider } from '../api'
import { useOrg } from '../ctx'
import { t } from '../i18n'
import { ModelSelect } from './NewAgent'
import { Select, type Option } from './Select'
import { Field } from './ui'

/** What an agent runs on: a model of a provider, or a model rule. */
export interface PickedModel {
  credential_id: string | null
  model: string
  model_rule_id: string | null
}

export function useModelRules() {
  const { org } = useOrg()
  return useQuery({ queryKey: ['model-rules', org.id], queryFn: () => api<ModelRule[]>(`/api/orgs/${org.id}/model-rules`) })
}

const RULE = 'rule:'

/** The provider and model fields of an agent. Model rules are listed with the providers. */
export function ModelPicker({ value, onChange }: { value: PickedModel; onChange: (v: PickedModel) => void }) {
  const { org } = useOrg()
  const providers = useQuery({ queryKey: ['providers', org.id], queryFn: () => api<Provider[]>(`/api/orgs/${org.id}/providers`), select: chatProviders })
  const rules = useModelRules()
  const rule = rules.data?.find((r) => r.id === value.model_rule_id)
  const provider = providers.data?.find((p) => p.id === value.credential_id)
  // A rule that lost its last model with its provider cannot run anything.
  const usable = (rules.data ?? []).filter((r) => r.models.length > 0 || r.id === value.model_rule_id)
  const pick = (v: string) => {
    if (v.startsWith(RULE)) {
      const r = rules.data!.find((x) => x.id === v.slice(RULE.length))!
      onChange({ model_rule_id: r.id, credential_id: r.models[0]?.credential_id ?? null, model: r.models[0]?.model ?? '' })
    } else {
      const p = providers.data!.find((x) => x.id === v)!
      // Off a rule, or to a provider with other models: start from its first one.
      const keep = !value.model_rule_id && (p.models.length === 0 || p.models.includes(value.model))
      onChange({ model_rule_id: null, credential_id: p.id, model: keep ? value.model : firstModel(p) })
    }
  }
  const group = usable.length ? t('nav.providers') : undefined
  const options: Option[] = [
    ...usable.map((r) => ({ value: RULE + r.id, label: r.name, group: t('rules.title') })),
    ...(providers.data ?? []).map((p) => ({ value: p.id, label: p.name, group })),
  ]
  return (
    <>
      <Field label={usable.length ? t('model.providerOrRule') : t('common.provider')}>
        <Select search value={value.model_rule_id ? RULE + value.model_rule_id : (value.credential_id ?? '')} onChange={pick} options={options} />
      </Field>
      {value.model_rule_id ? (
        <Field group label={t('col.models')}>
          <span className="flex min-h-[34px] flex-col justify-center gap-0.5 text-[12.5px]">
            {rule?.models.map((m, i) => (
              <span key={i} className="truncate" title={`${m.provider} · ${m.model}`}>
                <span className="font-mono text-fg-2">{m.model}</span> <span className="text-fg-3">{m.provider}</span>
              </span>
            ))}
            {rule && rule.models.length === 0 && <span className="text-warn">{t('rules.empty')}</span>}
          </span>
        </Field>
      ) : (
        <Field label={t('common.model')}>
          <ModelSelect provider={provider} value={value.model} onChange={(model) => onChange({ ...value, model })} />
        </Field>
      )}
    </>
  )
}
