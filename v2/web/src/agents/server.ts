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
export function checkOf(metric: string, instance: string, offers: DeviceOffer[], services: ServiceStatus[]): ServiceStatus | undefined {
  const offer = offers.find((o) => o.kind === 'agent' && o.metric === metric && o.instance === instance)
  return offer && services.find((s) => s.id === offer.service_id)
}

/** How many are in trouble, for a tab; `mild` when none is critical. */
export interface Trouble {
  bad: number
  mild: boolean
}

/** The checks in trouble of the agent's values that `is` picks. */
function troubledChecks(is: (metric: string) => boolean, offers: DeviceOffer[], services: ServiceStatus[]) {
  const ids = new Map(offers.filter((o) => o.kind === 'agent' && is(o.metric)).map((o) => [o.service_id, o.metric]))
  return services.filter((s) => ids.has(s.id) && (s.state === 'critical' || s.state === 'warning')).map((s) => ({ metric: ids.get(s.id) ?? '', critical: s.state === 'critical' }))
}

const sum = (found: Array<{ critical: boolean }>, bad = found.length): Trouble => ({ bad, mild: !found.some((f) => f.critical) })

export const diskTrouble = (offers: DeviceOffer[], services: ServiceStatus[]) => sum(troubledChecks((m) => /^(storage|disk)_/.test(m), offers, services))
export const networkTrouble = (offers: DeviceOffer[], services: ServiceStatus[]) => sum(troubledChecks((m) => m.startsWith('network_'), offers, services))

/** One check can stand for all services, and another for one of them: each
 * service or container counts once. Nobody hears of what no check watches,
 * so it does not count. */
export function systemTrouble(values: DeviceValue[], offers: DeviceOffer[], services: ServiceStatus[]): Trouble {
  const found = troubledChecks((m) => /^(services?|containers?)_/.test(m), offers, services)
  const of = (all: string, one: string, states: SystemService[]) => {
    const single = found.filter((f) => f.metric.startsWith(one)).length
    return found.some((f) => f.metric === all) ? Math.max(1, single, states.filter((s) => BAD.includes(s.state)).length) : single
  }
  return sum(found, of('services_trouble', 'service_', servicesOf(values)) + of('containers_trouble', 'container_', containersOf(values)))
}

/** What the agent said last of something there is one of. */
export const valueOf = (values: DeviceValue[] | undefined, metric: string) => values?.find((v) => v.metric === metric && v.instance === '' && v.value !== null)

/** One disk or network card, with what goes through it. */
export interface Flow {
  name: string
  /** By metric. */
  now: Partial<Record<string, number>>
}

/** By name: every instance of these metrics that is still there. */
export function flowsOf(values: DeviceValue[], metrics: string[]): Flow[] {
  const all = values.filter((v) => metrics.includes(v.metric) && v.value !== null)
  const newest = Math.max(...all.map((v) => v.at))
  const flows = new Map<string, Flow>()
  for (const v of all) {
    if (newest - v.at >= STALE) continue
    const flow = flows.get(v.instance) ?? { name: v.instance, now: {} }
    flow.now[v.metric] = v.value ?? undefined
    flows.set(v.instance, flow)
  }
  return [...flows.values()].sort((a, b) => a.name.localeCompare(b.name, 'en', { numeric: true }))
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
/** Those that need somebody. */
const BAD = ['failed', 'stopped', 'unhealthy', 'restarting']
/** What is this much older than the newest is not there any more (seconds). */
const STALE = 1800

/** Sorts by state: the lower, the worse. */
export const worstOf = (s: SystemService) => WORST.indexOf(s.state)

/** Not a state, but all those that need somebody. */
const TROUBLE = 'trouble'

/** Those with the words in their name, in this state. */
export function narrowed<T extends SystemService>(found: T[], words: string, state: string): T[] {
  const parts = words.toLowerCase().split(/\s+/)
  return found.filter((s) => parts.every((p) => s.name.toLowerCase().includes(p)) && (state === '' || (state === TROUBLE ? BAD.includes(s.state) : s.state === state)))
}

/** The states there are, to choose from, with how many have each. */
export function stateChoices(found: SystemService[]): Array<{ value: string; label: string }> {
  const count = (state: string) => narrowed(found, '', state).length
  const states = [...new Set(found.map((s) => s.state))].sort((a, b) => WORST.indexOf(a) - WORST.indexOf(b))
  return [{ value: TROUBLE, label: `in trouble (${count(TROUBLE)})` }, ...states.map((s) => ({ value: s, label: `${s} (${count(s)})` }))]
}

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
  return all
    .filter((v) => newest - v.at < STALE)
    .map((v) => {
      const [state = '', ...more] = (v.text ?? '').split(', ')
      return { name: v.instance, state, more: more.join(', ') }
    })
    .sort((a, b) => worstOf(a) - worstOf(b) || a.name.localeCompare(b.name))
}

/** How far the clock is off, in words. */
export function clockText(seconds: number): string {
  const off = Math.abs(seconds)
  if (off < 1) return 'On time'
  const n = off < 120 ? `${Math.round(off)} seconds` : `${Math.round(off / 60)} minutes`
  return `${n === '1 seconds' ? '1 second' : n} ${seconds > 0 ? 'ahead' : 'behind'}`
}

/** "8 of 9 running" */
export const runningText = (found: SystemService[]) => `${found.filter((c) => c.state === 'running').length} of ${found.length} running`

/** "none failed", "2 in trouble" */
export function failedText(found: SystemService[]): string {
  const bad = found.filter((s) => BAD.includes(s.state)).length
  return bad === 0 ? 'none in trouble' : `${bad} in trouble`
}
