export type FoundBy = 'both' | 'nagios' | 'sentinel'

export interface Side {
  /** Unix seconds. */
  from: number
  /** Null while it lasts. */
  to: number | null
  state: string
  output: string
  told: boolean
  downtime: boolean
}

export interface CompareRow {
  found_by: FoundBy
  host_id: number
  host: string
  service_id: number | null
  service: string | null
  nagios: Side | null
  sentinel: Side | null
  problem_id: number | null
}

export interface Comparison {
  covered: Array<{ from: number; to: number }>
  compared: number
  both: number
  only_nagios: number
  only_sentinel: number
  rows: CompareRow[]
  missing: Array<{ host: string; service: string | null; outages: number }>
  not_logs: string[]
}

const MATTERS = /^\[\d+\] ?(?:(?:HOST|SERVICE) (?:DOWNTIME )?ALERT: |(?:HOST|SERVICE) NOTIFICATION: |(?:CURRENT|INITIAL) (?:HOST|SERVICE) STATE: |Nagios |Successfully shutdown|.*shutting down\.\.\.)/
const HALF_HOUR = 1800

/** Leaves out the lines the server has no use for, which is most of a log.
 * A line now and then stays, as that is how it sees that no day is missing. */
export function slimLog(text: string): string {
  const kept: string[] = []
  let last = -Infinity
  let waiting: string | null = null
  for (const line of text.split(/\r?\n/)) {
    const at = /^\[(\d+)\]/.exec(line)
    if (!at) continue
    const time = Number(at[1])
    if (MATTERS.test(line) || Math.abs(time - last) >= HALF_HOUR) {
      kept.push(line)
      last = time
      waiting = null
    } else waiting = line
  }
  // Where it ends counts.
  if (waiting !== null) kept.push(waiting)
  // Something else altogether: let the server say so.
  return kept.length > 0 ? kept.join('\n') : text.slice(0, 1000)
}

/** The side that found it; Nagios's when both did. */
export const sideOf = (r: CompareRow): Side | null => r.nagios ?? r.sentinel

/** What to show of the outages. */
export interface Narrow {
  found: FoundBy | 'one' | 'all'
  /** Leave out shorter ones, in seconds. */
  least: number
}

export function narrowRows(rows: CompareRow[], { found, least }: Narrow, now: number): CompareRow[] {
  return rows.filter((r) => {
    const side = sideOf(r)
    if (!side || (side.to ?? now) - side.from < least) return false
    return found === 'all' || (found === 'one' ? r.found_by !== 'both' : r.found_by === found)
  })
}
