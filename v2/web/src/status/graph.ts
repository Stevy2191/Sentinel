import { bytes } from '../system/health'
import type { GraphSeries } from './types'

const NAMES: Record<string, string> = {
  rtt_avg: 'Round trip',
  loss: 'Packet loss',
  days_left: 'Days left',
  db_size_bytes: 'Database size',
  cpu_pct: 'CPU',
  memory_pct: 'Memory',
  disk_used_pct: 'Disk used',
  disk_free_bytes: 'Disk free',
  load_1m: 'Load, 1 minute',
}

/** `response_time` -> "Response time". */
export function metricName(s: Pick<GraphSeries, 'metric' | 'instance'>): string {
  const words = s.metric.replaceAll('_', ' ')
  const name = NAMES[s.metric] ?? words.charAt(0).toUpperCase() + words.slice(1)
  return s.instance ? `${name} (${s.instance})` : name
}

export function formatValue(v: number, unit: string): string {
  return withUnit(Math.abs(v) >= 100 ? Math.round(v) : Math.round(v * 10) / 10, unit)
}

/** A number as it is, such as a step of an axis. */
export function withUnit(n: number, unit: string): string {
  if (unit === 'B') return bytes(n)
  const text = n.toLocaleString('en-US')
  return unit === '%' ? `${text}%` : unit ? `${text} ${unit}` : text
}

export interface Plot {
  /** SVG path; broken where nothing was measured. */
  line: string
  low: number
  high: number
  last: number
  /** Pixels, for the point under the mouse. */
  xy: Array<[x: number, y: number]>
}

/** Fits points into a box. The y axis starts at zero, so a small wobble does
 * not look like an outage; `range` gives the axis instead. */
export function plot(points: Array<[number, number]>, from: number, to: number, width: number, height: number, range?: [low: number, high: number]): Plot | null {
  const last = points[points.length - 1]
  if (!last || to <= from) return null
  const values = points.map((p) => p[1])
  const high = Math.max(...values)
  const low = Math.min(...values)
  const [floor, ceiling] = range ?? [Math.min(0, low), high]
  const span = ceiling - floor || 1
  const xy = points.map(([at, v]): [number, number] => [
    round(((at - from) / (to - from)) * width),
    round(height - ((v - floor) / span) * height),
  ])
  const steps = points.slice(1).map((p, i) => p[0] - (points[i]?.[0] ?? 0)).sort((a, b) => a - b)
  const gap = 3 * (steps[Math.floor(steps.length / 2)] ?? 0)
  const line = xy
    .map(([x, y], i) => `${i === 0 || (points[i]?.[0] ?? 0) - (points[i - 1]?.[0] ?? 0) > gap ? 'M' : 'L'}${x} ${y}`)
    .join('')
  return { line, low, high, last: last[1], xy }
}

const round = (n: number) => Math.round(n * 10) / 10

/** Index of the point nearest to `x`. */
export function nearest(xy: Array<[number, number]>, x: number): number {
  let best = 0
  xy.forEach(([px], i) => {
    if (Math.abs(px - x) < Math.abs((xy[best]?.[0] ?? 0) - x)) best = i
  })
  return best
}
