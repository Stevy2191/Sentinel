import { metricName } from '../status/graph'
import type { FoundCheck } from './discovery'

/** What one device can be watched for, and the names of what is left out. */
export interface Offered {
  checks: FoundCheck[]
  without: readonly string[]
}

export interface CheckSort {
  key: string
  title: string
  /** How many devices have it, and on how many it is chosen. */
  hosts: number
  on: number
}

/** The checks of many devices as one choice each: all temperatures are one. */
function sortOf(c: FoundCheck): { key: string; title: string } {
  const metric = c.kind === 'snmp' && typeof c.params.metric === 'string' ? c.params.metric : null
  return metric ? { key: `snmp ${metric}`, title: metricName({ metric, instance: '' }) } : { key: `${c.kind} ${c.name}`, title: c.name }
}

export function checkSorts(all: Offered[]): CheckSort[] {
  const out = new Map<string, CheckSort>()
  for (const { checks, without } of all) {
    const own = new Map<string, { title: string; on: boolean }>()
    for (const c of checks) {
      const { key, title } = sortOf(c)
      own.set(key, { title, on: !without.includes(c.name) || !!own.get(key)?.on })
    }
    for (const [key, { title, on }] of own) {
      const g = out.get(key) ?? { key, title, hosts: 0, on: 0 }
      out.set(key, { ...g, hosts: g.hosts + 1, on: g.on + Number(on) })
    }
  }
  return [...out.values()]
}

/** What is left out once one sort of check is taken in or left out. */
export function withoutSort({ checks, without }: Offered, key: string, on: boolean): string[] {
  const names = checks.filter((c) => sortOf(c).key === key).map((c) => c.name)
  const rest = without.filter((n) => !names.includes(n))
  return on ? rest : [...rest, ...names]
}
