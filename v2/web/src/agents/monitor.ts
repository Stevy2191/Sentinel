// Which services of a server's system are monitored. The check of all of them
// leaves out those that are ignored (crates/sentinel-server/src/agents/checks.rs).
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useToast } from '../ui'

/** A service that was turned off a moment ago. */
export interface Changed {
  name: string
  /** It was in trouble. */
  warned: boolean
  /** The other servers where it was turned off with it. */
  others: number[]
}

const offer = (name: string) => ({ kind: 'agent', metric: 'service_state', instance: name })

/** Turns a service on or off, on this server and others. */
export function useMonitor(host: number) {
  const client = useQueryClient()
  const toast = useToast()
  return useMutation({
    mutationFn: ({ name, on, hosts = [host] }: { name: string; on: boolean; hosts?: number[] }) => api('POST', '/devices/offers', { hosts, offer: offer(name), ignore: !on }),
    onSuccess: () => client.invalidateQueries(),
    onError: (e) => toast.push({ kind: 'error', title: 'Could not change that', detail: e.message }),
  })
}

/** The other servers that have it and monitor it. */
export const useElsewhere = (host: number, name: string) =>
  useQuery({
    queryKey: ['host', host, 'offers', 'elsewhere', name],
    queryFn: ({ signal }) => api<{ hosts: number[] }>('GET', `/hosts/${host}/offers/elsewhere?${new URLSearchParams(offer(name)).toString()}`, undefined, signal),
  })

/** "1 other server", "37 other servers" */
export const othersText = (n: number) => (n === 1 ? '1 other server' : `${n.toLocaleString('en-US')} other servers`)
