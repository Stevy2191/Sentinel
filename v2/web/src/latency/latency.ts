import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface LatencyPoint {
  at: number
  best: number | null
  typical: number | null
  worst: number | null
  jitter: number | null
  /** Percent. */
  lost: number | null
}

export interface LatencyTarget {
  id: number
  name: string
  host_id: number
  host: string
  address: string | null
  circuit: string | null
  state: 'enabled' | 'disabled' | 'paused'
  status: string | null
  status_type: 'soft' | 'hard' | null
  output: string | null
  limits: { warn_rtt_ms: number; crit_rtt_ms: number; warn_loss_pct: number; crit_loss_pct: number } | null
  now: LatencyPoint | null
  points: LatencyPoint[]
}

export interface LatencyList {
  from: number
  to: number
  /** Seconds that a point stands for. */
  step: number
  targets: LatencyTarget[]
}

export const LATENCY_SPANS = [
  { hours: 3, label: '3 h', name: 'last 3 hours' },
  { hours: 24, label: '24 h', name: 'last 24 hours' },
  { hours: 168, label: '7 d', name: 'last 7 days' },
  { hours: 720, label: '30 d', name: 'last 30 days' },
  { hours: 8760, label: '1 y', name: 'last year' },
]

/** New numbers come once a minute. */
const EVERY = 60_000

export function useLatencyList(hours: number) {
  return useQuery({
    queryKey: ['latency', hours],
    queryFn: ({ signal }) => api<LatencyList>('GET', `/latency?hours=${hours}`, undefined, signal),
    refetchInterval: EVERY,
    placeholderData: (before) => before,
  })
}

export function useLatency(id: number, from: number, to: number) {
  return useQuery({
    queryKey: ['latency', 'one', id, from, to],
    queryFn: ({ signal }) => api<LatencyList>('GET', `/latency/${id}?from=${from}&to=${to}`, undefined, signal),
    placeholderData: (before) => before,
  })
}

/** An IP address, or a DNS name with a dot in it. */
export const isAddress = (text: string) => /^(\d{1,3}(\.\d{1,3}){3}|[0-9a-f]*:[0-9a-f:.]+|([a-z0-9_-]+\.)+[a-z][a-z0-9-]*)$/i.test(text)

const known = (all: Array<number | null>) => all.filter((v): v is number => v !== null)
const mean = (all: number[]) => (all.length ? all.reduce((a, b) => a + b, 0) / all.length : null)

/** What a piece of time was like. */
export function summary(points: LatencyPoint[]) {
  const typical = known(points.map((p) => p.typical)).sort((a, b) => a - b)
  const best = known(points.map((p) => p.best))
  const worst = known(points.map((p) => p.worst))
  return {
    best: best.length ? best.reduce((a, b) => Math.min(a, b)) : null,
    typical: typical[Math.floor(typical.length / 2)] ?? null,
    worst: worst.length ? worst.reduce((a, b) => Math.max(a, b)) : null,
    jitter: mean(known(points.map((p) => p.jitter))),
    lost: mean(known(points.map((p) => p.lost))),
  }
}

export function lossText(lost: number | null): string {
  if (lost === null) return '—'
  if (lost > 0 && lost < 0.1) return '<0.1%'
  return `${lost >= 10 || lost === 0 ? Math.round(lost) : lost.toFixed(1)}%`
}

export interface Shape {
  /** From best to worst, one piece for each time without a hole. */
  band: string
  line: string
}

/** The band and the line as SVG paths. A hole is where nothing was measured,
 * or nothing came back. */
export function shape(points: LatencyPoint[], step: number, x: (t: number) => number, y: (v: number) => number): Shape {
  const out: Shape = { band: '', line: '' }
  let run: Array<[number, number, number, number]> = []
  let last = 0
  const n = (v: number) => Number(v.toFixed(1))
  const flush = () => {
    if (run.length > 0) {
      // One point alone still shows.
      if (run.length === 1) run.push(run.map(([a, b, c, d]): [number, number, number, number] => [a + 1, b, c, d])[0]!)
      out.band += `M${run.map(([a, , , worst]) => `${n(a)} ${n(worst)}`).join('L')}L${[...run].reverse().map(([a, best]) => `${n(a)} ${n(best)}`).join('L')}Z`
      out.line += `M${run.map(([a, , typical]) => `${n(a)} ${n(typical)}`).join('L')}`
    }
    run = []
  }
  for (const p of points) {
    if (p.best === null || p.typical === null || p.worst === null) {
      flush()
      continue
    }
    if (run.length > 0 && p.at - last > step * 2.5) flush()
    run.push([x(p.at), y(p.best), y(p.typical), y(p.worst)])
    last = p.at
  }
  flush()
  return out
}

/** The top of the axis: one very slow answer must not flatten all the rest. */
export function topOf(points: LatencyPoint[]): number {
  const worst = known(points.map((p) => p.worst)).sort((a, b) => a - b)
  const typical = known(points.map((p) => p.typical))
  if (worst.length === 0) return 1
  const most = worst[Math.min(worst.length - 1, Math.floor(worst.length * 0.98))] ?? 1
  return Math.max(most, typical.reduce((a, b) => Math.max(a, b), 0)) || 1
}
