import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'

export interface HostKindCount {
  /** Such as "Server". */
  name: string
  hosts: number
}

/** The kinds the hosts on the Hosts page have, by name. Outside services have
 * a page of their own. */
export function useHostKinds() {
  return useQuery({ queryKey: ['status', 'host-kinds'], queryFn: ({ signal }) => api<HostKindCount[]>('GET', '/status/host-kinds?outside=false', undefined, signal), meta: LIVE })
}
