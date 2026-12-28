import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { isWatched } from './watching'

/** A site-to-site VPN tunnel of a firewall. */
export interface VpnTunnel {
  name: string
  state: 'up' | 'partly' | 'down'
  says: string
  gateway: string | null
  peer: { id: number; name: string } | null
  networks: string[]
  bps_in: number | null
  bps_out: number | null
  service_id: number | null
  service_state: 'enabled' | 'disabled' | 'paused' | null
  since: number | null
  traffic: Array<[at: number, bps: number]>
}

export const useTunnels = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'tunnels'], queryFn: ({ signal }) => api<VpnTunnel[]>('GET', `/hosts/${host}/tunnels`, undefined, signal), meta: LIVE })

/** Those that are down and should not be. */
export const troubled = (all: VpnTunnel[]) => all.filter((t) => t.state !== 'up' && isWatched(t)).length
