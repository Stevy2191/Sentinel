import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'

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

/** Somebody is told when it goes down. */
export const isWatched = (t: VpnTunnel) => t.service_id !== null && t.service_state === 'enabled'

/** Those that are down and should not be. */
export const troubled = (all: VpnTunnel[]) => all.filter((t) => t.state !== 'up' && isWatched(t)).length

/** Turns alerts of tunnels on or off: a check for each, which stays when it is
 * turned off, with its history. */
export function useAlerts(host: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: async ({ tunnels, on }: { tunnels: VpnTunnel[]; on: boolean }) => {
      const fresh = tunnels.filter((t) => t.service_id === null)
      if (on && fresh.length > 0) await api('POST', `/hosts/${host}/offers`, { watch: fresh.map((t) => ({ metric: 'tunnel_state', instance: t.name })) })
      for (const t of tunnels) if (t.service_id !== null && isWatched(t) !== on) await api('POST', `/services/${t.service_id}/state`, { state: on ? 'enabled' : 'disabled' })
    },
    onSettled: () => client.invalidateQueries(),
  })
}

/** What goes through as a line and the area below it, in a box of this size. */
export function area(points: Array<[number, number]>, width: number, height: number): { line: string; fill: string } | null {
  const [first, last] = [points[0], points.at(-1)]
  const most = points.reduce((m, p) => Math.max(m, p[1]), 0)
  if (!first || !last || last[0] === first[0] || most === 0) return null
  const xy = points.map(([at, v]) => `${(((at - first[0]) / (last[0] - first[0])) * width).toFixed(1)} ${(height - (v / most) * height).toFixed(1)}`)
  const line = `M${xy.join('L')}`
  return { line, fill: `${line}L${width} ${height}L0 ${height}Z` }
}
