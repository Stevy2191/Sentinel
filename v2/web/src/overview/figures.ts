import type { Severity } from '../host/host'
import type { HostState, ServiceState } from '../status/states'

/** `downtime`: in downtime now, however it is. `affected`: not well only
 * because of something in downtime. */
type Planned = 'downtime' | 'affected'

/** Every host once. One without a check of its own is `ok` or `trouble`, as
 * its services are. */
export type HostTotals = Partial<Record<HostState | Planned | 'ok' | 'trouble', number>>
export type ServiceTotals = Partial<Record<ServiceState | Planned, number>>

/** `GET /overview`. */
export interface Figures {
  /** Without outside services, which are in `outside`. */
  hosts: HostTotals
  outside: HostTotals
  services: ServiceTotals
  /** The worst by name, under each of the totals. */
  trouble: Record<'hosts' | 'services' | 'outside', { items: TroubledHost[]; total: number }>
  trend: TrendStep[]
  noisiest: Array<{ host: { id: number; name: string }; service: string; trigger: string; problem_id: number; times: number }>
  availability: { sites: Availability[]; categories: Availability[] }
}

export interface TroubledHost {
  host: { id: number; name: string }
  /** Its own, or else the worst of its services. */
  state: 'down' | 'unreachable' | 'critical' | 'warning' | 'unknown'
  critical: number
  warning: number
  unknown: number
  since: string | null
  /** What this is about: the host itself, or so many services. */
  checks: number
  acknowledged: number
}

export interface TrendStep {
  at: string
  problems: Partial<Record<Severity, number>>
  /** Alerts sent in it. */
  alerts: number
}

export interface Availability {
  name: string | null
  hosts: number
  day_pct: number
  month_pct: number
}

export const total = (counts: Record<string, number | undefined>) => Object.values(counts).reduce<number>((a, n) => a + (n ?? 0), 0)

const count = (n: number, one: string, many: string) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`

export const troubled = (s: ServiceTotals) => (s.critical ?? 0) + (s.warning ?? 0) + (s.unknown ?? 0)

/** Outside services that are not well. */
export const failing = (o: HostTotals) => (o.trouble ?? 0) + (o.down ?? 0) + (o.unreachable ?? 0)

/** Planned work in a few words; empty without any. A host in downtime has its
 * services in it too, so those are named only when no host is. */
function planned({ hosts, services }: Pick<Figures, 'hosts' | 'services'>): string {
  const [of, one, many] = hosts.downtime ? [hosts, 'host', 'hosts'] : [services, 'service', 'services']
  if (!of.downtime) return ''
  return `${count(of.downtime, one, many)} in planned downtime`
}

/** Is everything all right, in one line? Planned work is no trouble. */
export function verdict(f: Pick<Figures, 'hosts' | 'services' | 'outside'>): { icon: string; tone: 'ok' | 'warn' | 'crit' | 'muted'; text: string } {
  const { hosts, services, outside } = f
  const down = (hosts.down ?? 0) + (hosts.unreachable ?? 0)
  const trouble = troubled(services)
  const inTrouble = `${count(trouble, 'service is', 'services are')} in trouble`
  const others = failing(outside)
  const outsideTrouble = `${count(others, 'outside service is', 'outside services are')} in trouble`
  const too = others > 0 ? `, ${outsideTrouble}` : ''
  const work = planned(f)
  const affected = hosts.downtime ? hosts.affected : services.affected
  if (total(hosts) + total(outside) === 0) return { icon: '○', tone: 'muted', text: 'Nothing is being watched yet' }
  // What else is wrong stands right below it.
  if (down > 0) return { icon: '▼', tone: 'crit', text: `${count(down, 'host is', 'hosts are')} ${hosts.unreachable ? 'not up' : 'down'}` }
  if (trouble > 0) return { icon: '▲', tone: 'warn', text: work ? `${inTrouble}${too}, ${work}` : `All hosts are up, ${inTrouble}${too}` }
  if (others > 0) return { icon: '▲', tone: 'warn', text: work ? `${outsideTrouble}, ${work}` : `Your hosts are fine, ${outsideTrouble}` }
  return { icon: '✓', tone: 'ok', text: work ? `All good, ${work}${affected ? `, ${affected.toLocaleString('en-US')} more affected by it` : ''}` : 'Everything is OK' }
}

/** What is wrong with the services of a host, in a few words. */
export function servicesText({ state, critical, warning, unknown, checks }: TroubledHost): string {
  if (state === 'down' || state === 'unreachable') return `${count(checks, 'service', 'services')}, because it ${state === 'down' ? 'is down' : 'cannot be reached'}`
  return [critical && `${critical} critical`, warning && `${warning} warning`, unknown && `${unknown} unknown`].filter(Boolean).join(', ')
}

/** Whether somebody is on it; empty when nobody is. */
export const ackText = ({ checks, acknowledged }: Pick<TroubledHost, 'checks' | 'acknowledged'>) => (acknowledged === 0 ? '' : acknowledged >= checks ? 'acknowledged' : `${acknowledged} of ${checks} acknowledged`)

/** Beside the verdict: how many problems are open, and whether they need
 * someone. `strong` is what matters. */
export function openText(open: number, free: number): { before: string; strong: string; after: string } | null {
  if (open === 0) return null
  if (free === 0) return { before: `${count(open, 'open problem', 'open problems')}, `, strong: open === 1 ? 'acknowledged' : 'all acknowledged', after: '.' }
  const taken = open - free
  return { before: '', strong: `${count(free, 'problem needs', 'problems need')} someone.`, after: taken > 0 ? ` ${count(taken, 'more is', 'more are')} acknowledged.` : '' }
}

/** The three colors of a bar, from the bottom up. */
export const LAYERS = [
  { name: 'high or worse', of: ['disaster', 'high'], bar: 'bg-crit' },
  { name: 'warning or average', of: ['average', 'warning'], bar: 'bg-warn' },
  { name: 'information', of: ['information'], bar: 'bg-brand' },
] as const satisfies ReadonlyArray<{ name: string; of: readonly Severity[]; bar: string }>

export const layer = (step: TrendStep, of: readonly Severity[]) => of.reduce((n, s) => n + (step.problems[s] ?? 0), 0)

/** 99.996 -> "99.99%": never rounded up to a perfect 100. */
export function percent(pct: number): string {
  return `${(Math.floor(pct * 100 + 1e-6) / 100).toLocaleString('en-US', { maximumFractionDigits: 2 })}%`
}
