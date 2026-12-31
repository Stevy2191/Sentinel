import type { GraphLine, GraphValue } from '../graphs/graphs'
import { ERROR_KINDS } from './error-kinds'
import type { Port } from './ports'

/** One way to look at a port over time: values with one unit. */
export interface PortView {
  key: 'bits' | 'share' | 'trouble' | 'kinds' | 'packets' | 'light' | 'optic' | 'power'
  name: string
  values: GraphValue[]
}

const TRAFFIC = ['port.in', 'port.out']
const TROUBLE = ['port.in_errors', 'port.out_errors', 'port.in_discards', 'port.out_discards']
/** What ports have that are read every 5 minutes. */
const TROUBLE_IN_ALL = ['port.errors', 'port.discards']
const PACKETS = ['port.in_unicast', 'port.out_unicast', 'port.in_multicast', 'port.out_multicast', 'port.in_broadcast', 'port.out_broadcast']

/** The ways there are for a port, by what is measured on it. */
export function views(values: GraphValue[], port: Pick<Port, 'speed_bps' | 'kind'>): PortView[] {
  const of = (metrics: string[]) => metrics.flatMap((m) => values.find((v) => v.metric === m) ?? [])
  const traffic = of(TRAFFIC)
  const trouble = of(TROUBLE)
  const all: PortView[] = [
    { key: 'bits', name: 'Bits per second', values: traffic },
    // What VLANs and tunnels say of their speed means nothing.
    { key: 'share', name: 'Percent of its speed', values: port.speed_bps && port.kind !== 'virtual' ? traffic : [] },
    { key: 'trouble', name: 'Errors and discards', values: trouble.length ? trouble : of(TROUBLE_IN_ALL) },
    { key: 'kinds', name: 'Kinds of errors', values: of(ERROR_KINDS.map((k) => k.metric)) },
    { key: 'packets', name: 'Packets per second', values: of(PACKETS) },
    { key: 'light', name: 'Light of the optic', values: of(['port.light_in', 'port.light_out']) },
    { key: 'optic', name: 'Temperature of the optic', values: of(['port.optic_temp']) },
    { key: 'power', name: 'Power over Ethernet', values: of(['port.poe_power']) },
  ]
  return all.filter((v) => v.values.length > 0)
}

/** Traffic in percent of the speed the port has now. */
export function shareOf(line: GraphLine, speed: number): GraphLine {
  const pct = (n: number | null) => (n === null ? null : (n / speed) * 100)
  return { ...line, unit: '%', points: line.points.map(([t, v]) => [t, (v / speed) * 100]), low: pct(line.low), average: pct(line.average), high: pct(line.high), p95: pct(line.p95) }
}
