import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface RoutePoint {
  at: number
  route: number
  best: number | null
  typical: number | null
  worst: number | null
  lost: number | null
}

export interface RouteChange {
  at: number
  route: number
  step: number
  before: string
  before_name: string | null
  now: string
  now_name: string | null
}

export interface RouteHistory {
  host: { id: number; name: string }
  followed: boolean
  error: string
  end_answers: boolean
  step: number
  points: RoutePoint[]
  changes: RouteChange[]
}

export interface RouteStep {
  number: number
  addresses: string[]
  name: string | null
  lost: number
  best: number | null
  typical: number | null
  worst: number | null
  real_loss: boolean
}

export interface RouteFound {
  id: number
  at: number
  address: string
  reached: boolean
  steps: RouteStep[]
}

export const ROUTE_SPANS = [
  { hours: 24, label: '24 h', name: 'last 24 hours' },
  { hours: 168, label: '7 d', name: 'last 7 days' },
  { hours: 720, label: '30 d', name: 'last 30 days' },
]

export function useRouteHistory(host: number, hours: number) {
  return useQuery({
    enabled: host > 0,
    queryKey: ['outside', 'route', host, hours],
    queryFn: ({ signal }) => api<RouteHistory>('GET', `/outside/${host}/route?hours=${hours}`, undefined, signal),
    refetchInterval: 60_000,
    placeholderData: (before) => (before?.host.id === host ? before : undefined),
  })
}

export function useRouteFound(host: number, id: number | undefined) {
  return useQuery({
    enabled: id !== undefined,
    queryKey: ['outside', 'route', host, 'one', id],
    queryFn: ({ signal }) => api<RouteFound>('GET', `/outside/${host}/route/${id}`, undefined, signal),
    staleTime: Infinity,
    placeholderData: (before) => before,
  })
}

/** The changes of one moment belong together: a new way often changes several
 * steps at once. */
export function moments(changes: RouteChange[]): Array<{ at: number; route: number; changes: RouteChange[] }> {
  const out: Array<{ at: number; route: number; changes: RouteChange[] }> = []
  for (const c of changes) {
    const last = out.at(-1)
    if (last?.route === c.route) last.changes.push(c)
    else out.push({ at: c.at, route: c.route, changes: [c] })
  }
  for (const m of out) m.changes.sort((a, b) => a.step - b.step)
  return out
}
