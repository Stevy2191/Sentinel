import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Port } from '../devices/ports'
import type { Host } from '../host/host'

/** Every host, those of the site first. */
export function useHostsNear(site: number): Host[] {
  const all = useQuery({ queryKey: ['hosts', 'all'], queryFn: ({ signal }) => api<Host[]>('GET', '/hosts', undefined, signal) })
  const here = useQuery({ queryKey: ['hosts', 'in', site], queryFn: ({ signal }) => api<Host[]>('GET', `/hosts?folder_id=${site}`, undefined, signal) })
  const near = new Set(here.data?.map((h) => h.id))
  return [...(all.data ?? [])].sort((a, b) => Number(near.has(b.id)) - Number(near.has(a.id)) || a.name.localeCompare(b.name))
}

/** Its ports to choose from; one that is gone only when it is the chosen one. */
export const portOptions = (ports: Port[] | undefined, chosen: string) =>
  (ports ?? []).filter((p) => !p.gone || String(p.id) === chosen).map((p) => ({ value: String(p.id), label: p.description ? `${p.name} (${p.description})` : p.name }))
