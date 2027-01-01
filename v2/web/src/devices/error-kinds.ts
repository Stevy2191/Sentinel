import type { GraphLine } from '../graphs/graphs'

/** The kinds of errors that switches tell apart, and what is usually behind
 * each. The order is that of the page when they are equally many. */
export const ERROR_KINDS = [
  { metric: 'port.err_symbol', name: 'Symbol errors', cause: 'The signal itself is bad: weak light, a dirty connector, a bent fiber or a failing optic' },
  { metric: 'port.err_crc', name: 'CRC errors', cause: 'Damaged on the way: a bad cable, connector or optic, or interference' },
  { metric: 'port.err_short', name: 'Too short', cause: 'Often collisions, when one end runs at half duplex' },
  { metric: 'port.err_long', name: 'Too long', cause: 'The other end sends larger packets than this port takes (MTU)' },
  { metric: 'port.err_late', name: 'Late collisions', cause: 'One end runs at half duplex and the other at full, or the cable is too long' },
  { metric: 'port.err_inside', name: 'Lost in the switch', cause: 'They arrived well, but the switch could not take them in' },
  { metric: 'port.err_other', name: 'Other', cause: 'The switch counts them as errors and does not say which kind' },
] as const

export interface ErrorKind {
  name: string
  cause: string
  /** Packets in the time that was looked at. */
  count: number
}

/** They are read this often (seconds). */
const READ_EVERY = 300

/** The kinds a port had, the most frequent first. `step`: how far apart the
 * points are. */
export function errorKinds(lines: GraphLine[], step: number): ErrorKind[] {
  return ERROR_KINDS.flatMap(({ metric, name, cause }) => {
    const count = Math.round((lines.find((l) => l.metric === metric)?.points ?? []).reduce((sum, [, perSecond]) => sum + perSecond, 0) * Math.max(step, READ_EVERY))
    return count > 0 ? [{ name, cause, count }] : []
  }).sort((a, b) => b.count - a.count)
}
