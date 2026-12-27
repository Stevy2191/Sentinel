// The agent of one host and its disks. The server part:
// crates/sentinel-server/src/api/server_page.rs.
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { DeviceOffer } from '../devices/offers'
import type { DeviceValue } from '../devices/ports'
import { LIVE } from '../live/live'
import type { ServiceStatus } from '../status/types'

export interface Disk {
  /** `/var` or `C:`. */
  name: string
  percent: number
  used_bytes: number | null
  total_bytes: number | null
  full_in_days: number | null
  /** Known after two days. Then, without `full_in_days`, it does not get fuller. */
  pace_known: boolean
}

export interface Server {
  agent_id: number
  os: 'linux' | 'windows' | 'unknown'
  os_name: string
  version: string
  last_seen_at: string
  silent: boolean
  disks: Disk[]
}

/** `null` for a host without an agent. */
export const useServer = (host: number, enabled: boolean) =>
  useQuery({ enabled, queryKey: ['host', host, 'server'], queryFn: ({ signal }) => api<Server | null>('GET', `/hosts/${host}/server`, undefined, signal), meta: LIVE })

/** When a disk is full, at the pace of the last week. */
export function fullIn({ full_in_days: days, pace_known }: Pick<Disk, 'full_in_days' | 'pace_known'>): string {
  if (!pace_known) return 'Known after two days'
  if (days === null) return 'Not getting fuller'
  if (days >= 365) return 'Over a year'
  const [n, unit] = days < 2 ? [Math.round(days * 24), 'hour'] : days < 60 ? [Math.round(days), 'day'] : [Math.round(days / 30.4), 'month']
  return `About ${n} ${unit}${n === 1 ? '' : 's'}`
}

/** The check that watches one of the agent's values, if there is one. */
export function checkOf(metric: 'storage_pct' | 'service_state' | 'container_state', instance: string, offers: DeviceOffer[], services: ServiceStatus[]): ServiceStatus | undefined {
  const offer = offers.find((o) => o.kind === 'agent' && o.metric === metric && o.instance === instance)
  return offer && services.find((s) => s.id === offer.service_id)
}

/** A service of the server's system, such as `nginx`. */
export interface SystemService {
  name: string
  /** `running`, `failed` and so on; see `SERVICE_STATE` in the agent's catalog. */
  state: string
  /** What else is known, such as `exit code 1`. */
  more: string
}

export interface Container extends SystemService {
  cpu: number | null
  memory: number | null
  restarts: number | null
}

/** The worst first. */
const WORST = ['failed', 'stopped', 'unhealthy', 'restarting', 'starting', 'paused', 'running', 'ended', 'created', 'removing']
/** What is this much older than the newest is not there any more (seconds). */
const STALE = 1800

/** The services that start by themselves or are in trouble. */
export const servicesOf = (values: DeviceValue[]) => statesOf('service_state', values)

/** The containers of Docker, with what each uses. */
export function containersOf(values: DeviceValue[]): Container[] {
  const found = statesOf('container_state', values)
  const rest = new Map(values.filter((v) => v.metric.startsWith('container_')).map((v) => [`${v.metric} ${v.instance}`, v.value]))
  return found.map((c) => {
    // One that does not run uses nothing; what is left is from before.
    const now = (metric: string) => (c.state === 'stopped' || c.state === 'ended' || c.state === 'failed' ? null : (rest.get(`${metric} ${c.name}`) ?? null))
    return { ...c, cpu: now('container_cpu_pct'), memory: now('container_memory'), restarts: rest.get(`container_restarts ${c.name}`) ?? null }
  })
}

function statesOf(metric: string, values: DeviceValue[]): SystemService[] {
  const all = values.filter((v) => v.metric === metric && v.text !== null)
  const newest = Math.max(...all.map((v) => v.at))
  const rank = (s: SystemService) => WORST.indexOf(s.state)
  return all
    .filter((v) => newest - v.at < STALE)
    .map((v) => {
      const [state = '', ...more] = (v.text ?? '').split(', ')
      return { name: v.instance, state, more: more.join(', ') }
    })
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name))
}

/** How far the clock is off, in words. */
export function clockText(seconds: number): string {
  const off = Math.abs(seconds)
  if (off < 1) return 'On time'
  const n = off < 120 ? `${Math.round(off)} seconds` : `${Math.round(off / 60)} minutes`
  return `${n === '1 seconds' ? '1 second' : n} ${seconds > 0 ? 'ahead' : 'behind'}`
}
