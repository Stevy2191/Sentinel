import { views } from '../devices/port-views'
import type { Port } from '../devices/ports'
import { metricName } from '../status/graph'
import { MAX_VALUES, type GraphValue } from './graphs'

/** One line of the list on the Graphs page: values that make one graph. */
export interface Item {
  key: string
  name: string
  /** The description of a port. */
  detail?: string
  values: GraphValue[]
}

export interface PortItem extends Item {
  /** Other ways to look at it: errors, packets, its optic. */
  more: Item[]
}

export interface Browse {
  health: Item[]
  ports: PortItem[]
  checks: Item[]
  /** What is rarely looked at. */
  rest: Item[]
}

/** What people look for on a device, the first first. */
const HEALTH = ['cpu_pct', 'memory_pct', 'temperature', 'battery_charge', 'battery_minutes', 'ups_load', 'input_voltage', 'output_power', 'storage_pct', 'fan_speed', 'supply_pct', 'pages_printed', 'wifi_clients']
/** Said twice, or only a state. */
const NEVER = new Set(['port.in_used', 'port.out_used', 'part_state'])

const cut = (values: GraphValue[]) => values.slice(0, MAX_VALUES)

/** Everything measured on a host, in groups with plain names. */
export function browse(values: GraphValue[], ports: Port[]): Browse {
  const device = values.filter((v) => v.device && !v.metric.startsWith('port.') && !NEVER.has(v.metric))
  const metrics = [...new Set(device.map((v) => v.metric))]
  const item = (metric: string): Item => ({ key: metric, name: metricName({ metric, instance: '' }), values: cut(device.filter((v) => v.metric === metric)) })
  const checks = values.filter((v) => !v.device)
  const kinds = [...new Set(checks.map((v) => `${v.service}\n${v.unit}`))]
  return {
    health: HEALTH.filter((m) => metrics.includes(m)).map(item),
    rest: metrics.filter((m) => !HEALTH.includes(m)).map(item).sort((a, b) => a.name.localeCompare(b.name)),
    ports: ports.flatMap((p) => {
      const of = values.filter((v) => v.device && v.metric.startsWith('port.') && [p.name, p.long_name].includes(v.instance))
      const [first, ...more] = views(of, p).filter((v) => v.key !== 'share').map((v) => ({ key: `${p.id} ${v.key}`, name: v.key === 'bits' ? 'Traffic' : v.name, values: v.values }))
      return first ? [{ ...first, name: p.name || p.long_name, detail: p.description, more: [first, ...more] }] : []
    }),
    checks: kinds.map((key) => {
      const of = checks.filter((v) => `${v.service}\n${v.unit}` === key)
      const name = of[0]?.service || 'Host check'
      const twice = kinds.filter((k) => k.startsWith(`${of[0]?.service}\n`)).length > 1
      return { key, name: twice && of[0] ? `${name}: ${metricName({ metric: of[0].metric, instance: '' }).toLowerCase()}` : name, values: cut(of) }
    }),
  }
}
