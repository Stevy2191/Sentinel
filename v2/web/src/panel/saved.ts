import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { modelKey, type PortGroup } from './layout'

export interface SavedPanel {
  model: string
  groups: PortGroup[]
  saved_by: string
  saved_at: number
}

export const PANELS = ['front-panels']

/** How someone put a model's front panel right. */
export function useSavedPanel(model: string | null): SavedPanel | undefined {
  const all = useQuery({ enabled: !!model, queryKey: PANELS, queryFn: ({ signal }) => api<SavedPanel[]>('GET', '/front-panels', undefined, signal), staleTime: 60_000 })
  return model ? all.data?.find((p) => modelKey(p.model) === modelKey(model)) : undefined
}
