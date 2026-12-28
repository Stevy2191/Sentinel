import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { OnOff } from '../host/host'
import { LIVE } from '../live/live'
import type { PageOf, ServiceStatus } from '../status/types'
import type { Kind } from './kinds'

export interface Service {
  id: number
  host_id: number
  name: string
  kind: Kind
  params: Record<string, unknown>
  state: OnOff
  state_note: string
  status: { state: string; state_type: 'soft' | 'hard'; output: string; last_check: string | null } | null
  secrets_set: string[]
  push?: { last_ping: string | null; token?: string; path?: string }
}

export function useService(id: number, enabled = true) {
  return useQuery({ enabled, queryKey: ['service', id], queryFn: ({ signal }) => api<Service>('GET', `/services/${id}`, undefined, signal), meta: LIVE })
}

/** The service's row of the Services list: its state right now. */
export function useServiceStatus(id: number) {
  return useQuery({
    queryKey: ['status', 'service', id],
    queryFn: ({ signal }) => api<PageOf<ServiceStatus>>('GET', `/status/services?service_id=${id}`, undefined, signal),
    select: (p) => p.items[0],
    meta: LIVE,
  })
}

/** The address a job calls to report in. */
export const pushUrl = (path: string) => `${window.location.origin}${path}`
