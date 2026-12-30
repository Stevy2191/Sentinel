// The agent of one host and its disks. The server part:
// crates/sentinel-server/src/api/server_page.rs.
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { DeviceOffer } from '../devices/offers'
import type { DeviceValue } from '../devices/ports'
import { LIVE } from '../live/live'
import type { ServiceStatus } from '../status/types'
import { uptime } from '../system/health'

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

/** The check that watches one of the values of the agent, or of a media server, if there is one. */
export function checkOf(metric: string, instance: string, offers: DeviceOffer[], services: ServiceStatus[], kind: DeviceOffer['kind'] = 'agent'): ServiceStatus | undefined {
  const offer = offers.find((o) => o.kind === kind && o.metric === metric && o.instance === instance)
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

export const diskTrouble = (offers: DeviceOffer[], services: ServiceStatus[]) => sum(troubledChecks((m) => /^(storage|disk|raid)_/.test(m), offers, services))
export const networkTrouble = (offers: DeviceOffer[], services: ServiceStatus[]) => sum(troubledChecks((m) => m.startsWith('network_'), offers, services))

/** One check can stand for all services, and another for one of them: each
 * service, container or port counts once. Nobody hears of what no check watches,
 * so it does not count. */
export function systemTrouble(values: DeviceValue[], offers: DeviceOffer[], services: ServiceStatus[]): Trouble {
  const found = troubledChecks((m) => /^(services?|containers?|listening)_/.test(m), offers, services)
  const closed = found.filter((f) => f.metric === 'listening_port').length
  const of = (all: string, one: string, states: SystemService[]) => {
    const single = found.filter((f) => f.metric.startsWith(one)).length
    return found.some((f) => f.metric === all) ? Math.max(1, single, states.filter(isBad).length) : single
  }
  return sum(found, of('services_trouble', 'service_', servicesOf(values, offers)) + of('containers_trouble', 'container_', containersOf(values)) + closed)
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
  /** Only containers have one. */
  health?: string | null
  image?: string | null
  /** Only ports have one. */
  program?: string
  /** Somebody turned off that it is monitored. */
  off?: boolean
  /** That was a moment ago: it keeps its place in the list. */
  stays?: boolean
}

/** A port on which a program of the server listens, such as `443/tcp`. */
export interface OpenPort extends SystemService {
  program: string
}

export interface Container extends SystemService {
  cpu: number | null
  memory: number | null
  restarts: number | null
  /** `healthy`, `unhealthy` or `starting`; `null` without a check of its own,
   * or when its agent is too old to say. */
  health: string | null
  /** Since it started (seconds). */
  up: number | null
  image: string | null
  /** Since it was made (seconds). */
  imageAge: number | null
  /** `8080:80`, from the host into the container. */
  ports: string[]
  addresses: string[]
  /** Bits a second, in and out. */
  network: [number, number] | null
  /** Bytes a second, read and written. */
  disk: [number, number] | null
}

/** The worst first. */
const WORST = ['failed', 'degraded', 'rebuilding', 'stopped', 'unhealthy', 'restarting', 'starting', 'paused', 'running', 'healthy', 'ended', 'created', 'removing', 'open to the network', 'this server only']
/** Those that need somebody. */
const BAD = ['failed', 'degraded', 'rebuilding', 'stopped', 'unhealthy', 'restarting']
/** What is this much older than the newest is not there any more (seconds). */
const STALE = 1800

/** Whether it is well counts for more than that it runs. */
const stateOf = (s: SystemService) => (s.health === 'unhealthy' ? s.health : s.state)

/** Whether it needs somebody. One that nobody monitors does not. */
export const isBad = (s: SystemService) => !s.off && BAD.includes(stateOf(s))

/** Sorts by state: the lower, the worse. What nobody monitors is last. */
export const worstOf = (s: SystemService) => (s.off && !s.stays ? WORST.length : WORST.indexOf(stateOf(s)))

/** Not a state, but all those that need somebody. */
const TROUBLE = 'trouble'

/** Those with the words in their name or image, in this state. */
export function narrowed<T extends SystemService>(found: T[], words: string, state: string): T[] {
  const parts = words.toLowerCase().split(/\s+/)
  return found.filter((s) => parts.every((p) => `${s.name} ${s.image ?? ''} ${s.program ?? ''}`.toLowerCase().includes(p)) && (state === '' || (state === TROUBLE ? isBad(s) : s.state === state)))
}

/** The states there are, to choose from, with how many have each. */
export function stateChoices(found: SystemService[]): Array<{ value: string; label: string }> {
  const count = (state: string) => narrowed(found, '', state).length
  const states = [...new Set(found.map((s) => s.state))].sort((a, b) => WORST.indexOf(a) - WORST.indexOf(b))
  const choices = states.map((s) => ({ value: s, label: `${s} (${count(s)})` }))
  // A port is never in trouble by itself.
  return states.includes('open to the network') || states.includes('this server only') ? choices : [{ value: TROUBLE, label: `in trouble (${count(TROUBLE)})` }, ...choices]
}

/** Whole days once there is one. */
export const upFor = (seconds: number) => uptime(seconds < 86_400 ? seconds : seconds - (seconds % 86_400))

/** `8080:80` as `8080 → 80`; the last colon is the one between them. */
export const portText = (port: string) => port.replace(/:([^:]*)$/, ' → $1')

/** The services that start by themselves or are in trouble. One with a check
 * of its own is always monitored. */
export function servicesOf(values: DeviceValue[], offers: DeviceOffer[] = []): SystemService[] {
  const off = new Set(offers.filter((o) => o.kind === 'agent' && o.metric === 'service_state' && o.ignored && o.service_id === null).map((o) => o.instance))
  return statesOf('service_state', values).map((s) => (off.has(s.name) ? { ...s, off: true } : s))
}

/** Arrays and ZFS pools: disks of which one may break. */
export const raidOf = (values: DeviceValue[]) => statesOf('raid_state', values)

/** The containers of Docker, with what each uses. */
export function containersOf(values: DeviceValue[]): Container[] {
  const found = statesOf('container_state', values)
  const about = values.filter((v) => v.metric.startsWith('container_'))
  const newest = Math.max(...about.map((v) => v.at))
  const rest = new Map(about.filter((v) => newest - v.at < STALE).map((v) => [`${v.metric} ${v.instance}`, v]))
  return found.map((c) => {
    const said = (metric: string) => rest.get(`${metric} ${c.name}`)?.text ?? 'none'
    const list = (metric: string) => (said(metric) === 'none' ? [] : said(metric).split(', '))
    // One that does not run uses nothing; what is left is from before.
    const runs = !['stopped', 'ended', 'failed'].includes(c.state)
    const now = (metric: string) => (runs ? (rest.get(`${metric} ${c.name}`)?.value ?? null) : null)
    const both = (a: string, b: string): [number, number] | null => {
      const [one, two] = [now(a), now(b)]
      return one === null || two === null ? null : [one, two]
    }
    // The agent has one word for both, and an old one no other.
    const well = c.state === 'unhealthy' || c.state === 'starting' ? c.state : said('container_health')
    return {
      ...c,
      state: c.state === well ? 'running' : c.state,
      health: !runs || well === 'none' ? null : well,
      cpu: now('container_cpu_pct'),
      memory: now('container_memory'),
      restarts: rest.get(`container_restarts ${c.name}`)?.value ?? null,
      up: now('container_uptime'),
      image: rest.get(`container_image ${c.name}`)?.text ?? null,
      imageAge: rest.get(`container_image_age ${c.name}`)?.value ?? null,
      ports: list('container_ports'),
      addresses: list('container_address'),
      network: both('container_in', 'container_out'),
      disk: both('container_read', 'container_written'),
    }
  })
}

/** The ports on which something listens. Docker itself listens for its
 * containers, so the container is named that a port leads to. */
export function portsOf(values: DeviceValue[], containers: Container[]): OpenPort[] {
  const behind = new Map(containers.flatMap((c) => c.ports.map((p) => [hostPort(p), c.name])))
  return statesOf('listening_port', values).map((p) => {
    const container = p.more === 'docker' ? behind.get(p.name) : undefined
    return { ...p, more: '', program: container ? `container ${container}` : p.more }
  })
}

/** `127.0.0.1:53:5353/udp` is `53/udp` on the host. */
function hostPort(port: string): string {
  const [way = '', protocol = 'tcp'] = port.split('/')
  return `${way.split(':').at(-2) ?? ''}/${protocol}`
}

/** "3 open to the network" */
export const openText = (ports: OpenPort[]) => `${ports.filter((p) => p.state === 'open to the network').length} open to the network`

function statesOf(metric: string, values: DeviceValue[]): SystemService[] {
  const all = values.filter((v) => v.metric === metric && v.text !== null)
  const newest = Math.max(...all.map((v) => v.at))
  return all
    .filter((v) => newest - v.at < STALE)
    .map((v) => {
      const [state = '', ...more] = (v.text ?? '').split(', ')
      return { name: v.instance, state, more: more.join(', ') }
    })
    .sort((a, b) => worstOf(a) - worstOf(b) || a.name.localeCompare(b.name, 'en', { numeric: true }))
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

/** "none in trouble", "2 in trouble · 1 not monitored" */
export function failedText(found: SystemService[]): string {
  const bad = found.filter(isBad).length
  const off = found.filter((s) => s.off).length
  return `${bad === 0 ? 'none' : bad} in trouble${off === 0 ? '' : ` · ${off} not monitored`}`
}
