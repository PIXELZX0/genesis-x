import { useQuery } from '@tanstack/react-query'
import { api } from '../api'

/** The models of the right type a provider offers, for a model field to suggest. Only admins may ask; an empty provider asks nothing. */
export function useSuggestedModels(provider: string, use: 'embedding' | 'speech' | 'voice' | 'decision', model = '') {
  const q = useQuery({
    queryKey: ['suggested-models', provider, use, model],
    queryFn: () => api<{ models: string[]; live_models?: string[]; voices?: { id: string; name: string }[] }>(`/api/providers/${provider}/suggested-models?for=${use}${model ? `&model=${encodeURIComponent(model)}` : ''}`),
    enabled: !!provider,
    staleTime: 5 * 60_000,
  })
  return q.data
}
