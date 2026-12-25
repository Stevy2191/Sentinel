import type { GraphValue } from '../graphs/graphs'
import type { HostKind } from './host-kinds'

/** So many fit beside each other. */
const MOST = 4

/** What says most about a device, by what it is. */
const OF: Partial<Record<HostKind, string[]>> = {
  ups: ['battery_charge', 'ups_load', 'input_voltage'],
  network: ['cpu_pct', 'memory_pct', 'temperature'],
  // A page count only climbs: nothing to see in a day.
  printer: [],
}
const ANY = ['cpu_pct', 'memory_pct', 'temperature', 'storage_pct']

/** The values shown on a host's Overview: a few of the device itself, then
 * how fast it answers, then its other checks. */
export function dayValues(kind: HostKind, values: GraphValue[]): GraphValue[] {
  const device = (OF[kind] ?? ANY).flatMap((m) => values.find((v) => v.device && v.metric === m) ?? [])
  const answers = values.filter((v) => !v.device && v.service === '')
  const checks = values.filter((v) => !v.device && v.service !== '' && v.unit === 'ms' && !v.metric.includes('jitter') && !answers.some((a) => a.metric === v.metric))
  // Lost packets are only worth a place when there is little else.
  const speed = answers.filter((v) => v.metric !== 'loss')
  const lost = answers.filter((v) => v.metric === 'loss')
  return [...device, ...speed, ...(device.length ? [] : [...lost, ...checks])].slice(0, MOST)
}
