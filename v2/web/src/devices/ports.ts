import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { HostKind } from '../host/host-kinds'
import { LIVE } from '../live/live'
import type { DeviceFacts } from './devices'

export type Role = 'uplink' | 'network_link' | 'wan' | 'server' | 'access_point' | 'phone' | 'access' | 'unused'

export interface Port {
  /** Stays when the device gives it another number. */
  id: number
  name: string
  long_name: string
  description: string
  kind: 'physical' | 'bundle' | 'virtual'
  number: number | null
  gone: boolean
  mac: string | null
  speed_bps: number | null
  duplex: 'half' | 'full' | null
  vlan: number | null
  /** As in `10,20-30`. */
  tagged_vlans: string
  admin_status: string
  oper_status: string
  /** Since when it is down. */
  down_since: number | null
  /** The check that watches it. */
  service_id: number | null
  role: Role
  /** Why, in words. */
  role_reason: string
  /** A person chose it. */
  role_set: boolean
  /** The id of the bundle it is part of. */
  bundle: number | null
  /** How much goes through now, by metric. */
  values: Record<string, number | undefined>
  /** Power over Ethernet; `null` when the device does not say. */
  poe: 'on' | 'waiting' | 'off' | 'fault' | 'test' | null
  read_at: number | null
}

export interface DeviceValue {
  metric: string
  instance: string
  label: string
  unit: string
  value: number | null
  text: string | null
  low: number | null
  high: number | null
  at: number
}

export interface KnownDevice {
  /** The type of host it is, as its profile says. */
  kind: HostKind | null
  profile: { id: string; name: string } | null
  credential: { id: number; name: string } | null
  facts: DeviceFacts
  description: string | null
  booted_at: number | null
  restarted_at: number | null
  looked_at: number | null
}

export const useDevice = (host: number, enabled: boolean) =>
  useQuery({ enabled, queryKey: ['host', host, 'device'], queryFn: ({ signal }) => api<{ device: KnownDevice | null }>('GET', `/hosts/${host}/device`, undefined, signal), select: (d) => d.device, meta: LIVE })

/** A check of a port, as it is added. */
export const portCheck = (p: Pick<Port, 'id' | 'name'>) => ({ name: `Interface ${p.name}`, kind: 'snmp', params: { part: 'port', instance: String(p.id) } })

export const usePorts = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'ports'], queryFn: ({ signal }) => api<Port[]>('GET', `/hosts/${host}/ports`, undefined, signal), meta: LIVE })

export interface PortMonth {
  /** `2026-12`. */
  month: string
  in_p95: number | null
  out_p95: number | null
  in_bytes: number | null
  out_bytes: number | null
  /** How much of the month, up to now, was measured: 0 to 1. */
  measured: number
}

/** So many can be added up. */
export const MAX_TOGETHER = 12

/** Traffic by month, the latest first; of several ports together. */
export const usePortMonths = (host: number, ports: number[]) =>
  useQuery({ queryKey: ['host', host, 'months', ports.join()], queryFn: ({ signal }) => api<{ time_zone: string; months: PortMonth[] }>('GET', `/hosts/${host}/ports/months?ports=${ports.join()}`, undefined, signal), staleTime: 300_000 })

/** `2026-12` -> "December 2026". */
export const monthName = (month: string) => new Date(`${month}-15T12:00:00Z`).toLocaleDateString('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' })

/** Without ports of a bundle that is there too: it counts what they carry. */
export const notTwice = <P extends Pick<Port, 'id' | 'bundle'>>(ports: P[]): P[] => ports.filter((p) => !ports.some((b) => b.id === p.bundle))

export const portPath = (host: number, port: number) => `/hosts/${host}/ports/${port}`

export const useDeviceValues = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'values'], queryFn: ({ signal }) => api<DeviceValue[]>('GET', `/hosts/${host}/values`, undefined, signal), meta: LIVE })

export type PortState = 'up' | 'down' | 'off' | 'gone'

/** `off` is on purpose: someone turned it off on the device. */
export function portState(p: Pick<Port, 'gone' | 'admin_status' | 'oper_status'>): PortState {
  if (p.gone) return 'gone'
  if (p.admin_status === 'down') return 'off'
  return p.oper_status === 'up' ? 'up' : 'down'
}

/** The busier direction, in percent of its speed. */
export function loadOf(p: Pick<Port, 'values'>): number | null {
  const used = [p.values['port.in_used'], p.values['port.out_used']].filter((v) => v !== undefined)
  return used.length ? Math.max(...used) : null
}

const sum = (p: Pick<Port, 'values'>, metrics: string[]) => {
  const all = metrics.map((m) => p.values[m]).filter((v) => v !== undefined)
  return all.length ? all.reduce((a, b) => a + b, 0) : null
}

/** Errors and discards of both directions, each second. */
export const errorsOf = (p: Pick<Port, 'values'>) => sum(p, ['port.in_errors', 'port.out_errors', 'port.in_discards', 'port.out_discards'])
export const trafficOf = (p: Pick<Port, 'values'>) => sum(p, ['port.in', 'port.out'])

/** Those with a connector, and bundles of those: not VLANs and tunnels, nor
 * the empty bundles that some switches list for people to use one day. */
export function realPorts<P extends Pick<Port, 'id' | 'kind' | 'bundle' | 'oper_status'>>(ports: readonly P[]): P[] {
  const used = new Set(ports.map((p) => p.bundle))
  return ports.filter((p) => p.kind === 'physical' || (p.kind === 'bundle' && (used.has(p.id) || p.oper_status === 'up')))
}

/** The busiest of the ports, those that carry anything. */
export const busiest = (ports: Port[], most: number) =>
  realPorts(ports)
    .filter((p) => !p.gone && (trafficOf(p) ?? 0) > 0)
    .sort((a, b) => (trafficOf(b) ?? 0) - (trafficOf(a) ?? 0))
    .slice(0, most)

/** Worth a look: it is up, and loses packets to errors or is nearly full. */
export function isTroubled(p: Port): boolean {
  return portState(p) === 'up' && ((sum(p, ['port.in_errors', 'port.out_errors']) ?? 0) >= 0.1 || (loadOf(p) ?? 0) >= 90)
}
