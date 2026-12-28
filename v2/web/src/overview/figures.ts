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
  trend: TrendStep[]
  noisiest: Array<{ host: { id: number; name: string }; service: string; trigger: string; problem_id: number; times: number }>
  availability: { sites: Availability[]; categories: Availability[] }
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
  if (down > 0) return { icon: '▼', tone: 'crit', text: `${count(down, 'host is', 'hosts are')} not up${trouble > 0 ? `, ${inTrouble}` : ''}${too}` }
  if (trouble > 0) return { icon: '▲', tone: 'warn', text: work ? `${inTrouble}${too}, ${work}` : `All hosts are up, ${inTrouble}${too}` }
  if (others > 0) return { icon: '▲', tone: 'warn', text: work ? `${outsideTrouble}, ${work}` : `Your hosts are fine, ${outsideTrouble}` }
  return { icon: '✓', tone: 'ok', text: work ? `All good, ${work}${affected ? `, ${affected.toLocaleString('en-US')} more affected by it` : ''}` : 'Everything is OK' }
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
