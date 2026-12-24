import type { Severity } from '../host/host'
import type { HostState, ServiceState } from '../status/states'

/** `GET /overview`. */
export interface Figures {
  hosts: Partial<Record<HostState, number>>
  services: Partial<Record<ServiceState, number>>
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

/** Is everything all right, in one line? */
export function verdict({ hosts, services }: Pick<Figures, 'hosts' | 'services'>): { icon: string; tone: 'ok' | 'warn' | 'crit' | 'muted'; text: string } {
  const down = (hosts.down ?? 0) + (hosts.unreachable ?? 0)
  const trouble = (services.critical ?? 0) + (services.warning ?? 0) + (services.unknown ?? 0)
  const inTrouble = count(trouble, 'service is', 'services are')
  if (total(hosts) === 0) return { icon: '○', tone: 'muted', text: 'Nothing is being watched yet' }
  if (down > 0) return { icon: '▼', tone: 'crit', text: `${count(down, 'host is', 'hosts are')} not up${trouble > 0 ? `, ${inTrouble} in trouble` : ''}` }
  if (trouble > 0) return { icon: '▲', tone: 'warn', text: `All hosts are up, ${inTrouble} in trouble` }
  return { icon: '✓', tone: 'ok', text: 'Everything is OK' }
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
