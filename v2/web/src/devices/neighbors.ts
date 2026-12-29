import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { bits } from '../status/graph'

interface Ref {
  id: number
  name: string
}

/** What is on the other end of a port. All text is from devices. */
export interface Neighbor {
  port: Ref | null
  name: string
  /** The host it is, for those who may see that. */
  host: Ref | null
  in_sentinel: boolean
  its_port: string
  its_port_id: number | null
  kind: 'switch' | 'router' | 'access_point' | 'phone' | 'server' | 'other'
  description: string
  /** Of the host it is, when that is read over SNMP. */
  model: string | null
  address: string | null
  told_by: string[]
  last_seen: number
  gone: boolean
}

export interface Bundle {
  port: Ref
  to: Ref | null
  to_name: string | null
  to_port: string | null
  ports: Array<Ref & { up: boolean }>
  speed_bps: number
  full_speed_bps: number
}

export const useNeighbors = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'neighbors'], queryFn: ({ signal }) => api<{ bundles: Bundle[]; neighbors: Neighbor[] }>('GET', `/hosts/${host}/neighbors`, undefined, signal), meta: LIVE })

const KINDS: Record<Neighbor['kind'], string> = { switch: 'Switch', router: 'Router', access_point: 'Access point', phone: 'Phone', server: 'Server', other: '' }

/** "Access point"; empty for one that nobody knows. */
export const whatKind = (kind: Neighbor['kind']) => KINDS[kind]

/** Longer than this is a whole sentence about its software. */
const SHORT = 40

/** What it is in a few words: its model, or how what it says of itself
 * begins ("UDM-SE, 4.4.6, Linux" is "UDM-SE"), else what we take it for. */
export function whatIs(n: Pick<Neighbor, 'model' | 'description' | 'kind'>): string {
  if (n.model) return n.model
  const said = n.description.trim()
  const begins = said.length <= SHORT ? said : (said.split(/[,;\n]/)[0] ?? '').trim()
  return (begins.length <= SHORT && begins) || KINDS[n.kind] || (said ? `${said.slice(0, SHORT - 1).trim()}…` : '—')
}

/** What is on each port now, by port. */
export function byPort(all: Neighbor[]): Map<number, Neighbor[]> {
  const out = new Map<number, Neighbor[]>()
  for (const n of all) if (n.port && !n.gone) out.set(n.port.id, [...(out.get(n.port.id) ?? []), n])
  return out
}

/** `20 Gb/s`, or `1 of 2 Gb/s` when a part of it is down. */
export function bundleSpeed(b: Pick<Bundle, 'speed_bps' | 'full_speed_bps'>): string {
  if (!b.full_speed_bps) return '—'
  const full = bits(b.full_speed_bps)
  if (b.speed_bps === b.full_speed_bps) return full
  const now = bits(b.speed_bps)
  const [n, unit] = now.split(' ')
  return b.speed_bps === 0 ? `0 of ${full}` : `${full.endsWith(` ${unit}`) ? n : now} of ${full}`
}

/** Nobody watches it yet, and it could be. Phones are left alone: there are
 * many, and nobody waits for one. */
export const canAdd = (n: Neighbor): n is Neighbor & { address: string } => !n.in_sentinel && !n.gone && n.kind !== 'phone' && !!n.address

export const hostKindOf = (n: Pick<Neighbor, 'kind'>) => (['switch', 'router', 'access_point'].includes(n.kind) ? 'network' : 'device')

/** The form for it, with what is known filled in. */
export function addLink(n: Neighbor, folder: number, from: number): string | null {
  if (!canAdd(n)) return null
  const what = hostKindOf(n)
  return `/config/hosts/new?${new URLSearchParams({ what, folder: String(folder), address: n.address, name: n.name, back: `/hosts/${from}?tab=neighbors` })}`
}
