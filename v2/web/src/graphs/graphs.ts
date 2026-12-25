import { csvCell } from './csv'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { breaks, metricName } from '../status/graph'

/** Something that is measured and can be drawn. */
export interface GraphValue {
  id: number
  host_id: number
  host: string
  service: string
  /** Read from the device itself. */
  device: boolean
  metric: string
  /** The name of a port or a sensor. */
  instance: string
  unit: string
}

export interface GraphLine extends GraphValue {
  points: Array<[at: number, value: number]>
  low: number | null
  average: number | null
  high: number | null
  p95: number | null
}

/** A problem or a planned downtime. */
export interface GraphSpan {
  id: number
  kind: 'problem' | 'downtime'
  host: string
  what: string
  from: number
  to: number | null
}

export interface GraphLines {
  from: number
  to: number
  step: number
  lines: GraphLine[]
  spans: GraphSpan[]
}

export interface GraphContent {
  series: number[]
  hours: number
  draw: 'line' | 'area'
  fit: boolean
  stack: boolean
  total: boolean
}

export interface SavedGraph {
  id: number
  name: string
  owner: string
  mine: boolean
  may_edit: boolean
  shared: boolean
  content: GraphContent
}

export const MAX_VALUES = 8

/** Colors by place: a value keeps its color when another one goes. */
export const COLORS = ['text-s1', 'text-s2', 'text-s3', 'text-s4', 'text-s5', 'text-s6', 'text-s7', 'text-s8'] as const

/** What it measures, without the host: "Te1/1/1 in", "Ping: Round trip". */
export function valueName(v: Pick<GraphValue, 'service' | 'metric' | 'instance'>): string {
  const name = metricName({ metric: v.metric, instance: '' })
  if (v.metric.startsWith('port.')) return `${v.instance} ${name.charAt(0).toLowerCase()}${name.slice(1)}`
  const which = v.instance ? `${name}, ${/^\d+$/.test(v.instance) ? `sensor ${v.instance}` : v.instance}` : name
  return v.service ? `${v.service}: ${which}` : which
}

export const useGraphData = (ids: number[], from: number, to: number, enabled = true) =>
  useQuery({
    enabled: enabled && ids.length > 0,
    queryKey: ['graphs', 'data', ids.join(), from, to],
    queryFn: ({ signal }) => api<GraphLines>('GET', `/graphs/data?ids=${ids.join()}&from=${from}&to=${to}`, undefined, signal),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
  })

export const useSavedGraphs = () => useQuery({ queryKey: ['graphs', 'saved'], queryFn: ({ signal }) => api<SavedGraph[]>('GET', '/graphs', undefined, signal) })

export type Points = Array<[at: number, value: number]>

/** Values read at slightly different moments, brought to the same ones, so
 * that they can be added up. `null` where a value was not measured. */
export function together(lines: Points[], step: number): { at: number[]; values: Array<Array<number | null>> } {
  const longest = lines.reduce((a, b) => (b.length > a.length ? b : a), [])
  const gaps = longest.slice(1).map((p, i) => p[0] - (longest[i]?.[0] ?? 0)).sort((a, b) => a - b)
  const every = Math.max(1, step || (gaps[Math.floor(gaps.length / 2)] ?? 60))
  const slot = (t: number) => Math.floor(t / every)
  const slots = [...new Set(lines.flatMap((l) => l.map((p) => slot(p[0]))))].sort((a, b) => a - b)
  const values = lines.map((l) => {
    const by = new Map(l.map((p) => [slot(p[0]), p[1]]))
    // A reading that came just after its slot still counts for it.
    return slots.map((s) => by.get(s) ?? by.get(s - 1) ?? null)
  })
  return { at: slots.map((s) => s * every), values }
}

/** The same for adding up: a value that is read less often than another keeps
 * counting between its readings, but not where some are missing. */
function filled(lines: Points[], step: number) {
  const { at, values } = together(lines, step)
  return {
    at,
    values: values.map((v, n) => {
      const line = lines[n] ?? []
      const broken = breaks(line.map((p) => p[0]))
      let next = 0
      return v.map((known, i) => {
        const t = at[i] ?? 0
        while (next < line.length && (line[next]?.[0] ?? 0) <= t) next += 1
        const inside = next > 0 && next < line.length && !broken[next]
        return known ?? (inside ? (line[next - 1]?.[1] ?? null) : null)
      })
    }),
  }
}

/** Each value on top of those before it. */
export function stacked(lines: Points[], step: number): Points[] {
  const { at, values } = filled(lines, step)
  const sum = at.map(() => 0)
  return values.map((v) => at.map((t, i): [number, number] => [t, (sum[i] = (sum[i] ?? 0) + (v[i] ?? 0))]))
}

/** All of them together, where at least one was measured. */
export function total(lines: Points[], step: number): Points {
  const { at, values } = filled(lines, step)
  return at.map((t, i) => [t, values.reduce((a, v) => a + (v[i] ?? 0), 0)])
}

/** The graph as a table for a spreadsheet; times are UTC. */
export function csv(lines: GraphLine[], step: number): string {
  const { at, values } = together(lines.map((l) => l.points), step)
  const head = ['Time (UTC)', ...lines.map((l) => `${l.host} ${valueName(l)}${l.unit ? ` (${l.unit})` : ''}`)]
  const rows = at.map((t, i) => [new Date(t * 1000).toISOString().slice(0, 19).replace('T', ' '), ...values.map((v) => v[i] ?? '')].join(','))
  return [head.map(csvCell).join(','), ...rows].join('\r\n') + '\r\n'
}

export interface Layout {
  title: string
  values: GraphValue[]
}

/** First what tells most about a device. */
const FIRST = ['cpu_pct', 'memory_pct', 'temperature', 'storage_pct', 'fan_speed']
const NOT_ALONE = new Set(['port.in_used', 'port.out_used', 'part_state'])

/** The graphs of a host nobody has set up: its health, its checks, then the
 * ports with the most traffic. `busy` are port names, the busiest first. */
export function defaultLayout(values: GraphValue[], busy: string[]): Layout[] {
  const device = values.filter((v) => v.device && !v.metric.startsWith('port.') && !NOT_ALONE.has(v.metric))
  const place = (m: string) => (FIRST.includes(m) ? FIRST.indexOf(m) : FIRST.length)
  const metrics = [...new Set(device.map((v) => v.metric))].sort((a, b) => place(a) - place(b) || a.localeCompare(b))
  const group = (title: string, of: GraphValue[]): Layout => ({ title, values: of.slice(0, MAX_VALUES) })
  const health = metrics.map((m) => group(metricName({ metric: m, instance: '' }), device.filter((v) => v.metric === m)))
  const ports = busy.flatMap((name) => {
    const of = values.filter((v) => v.instance === name && ['port.in', 'port.out'].includes(v.metric))
    return of.length ? [group(name, of)] : []
  })
  const checks = values.filter((v) => !v.device)
  const measured = [...new Set(checks.map((v) => `${v.service}\n${v.unit}`))].map((key) => {
    const of = checks.filter((v) => `${v.service}\n${v.unit}` === key)
    const name = of[0]?.service || 'Host check'
    // Milliseconds and percent of one check are two graphs.
    return group(of.length === 1 && of[0] ? `${name}: ${metricName({ metric: of[0].metric, instance: of[0].instance })}` : name, of)
  })
  return [...health, ...ports, ...measured]
}

/** Everything the page shows, as its address says it. */
export interface View {
  /** The device whose values are listed. */
  host: number | null
  /** The saved graph it started from. */
  saved: number | null
  content: GraphContent
  /** A piece of time someone picked, instead of the last so many hours. */
  between: [from: number, to: number] | null
  spans: boolean
  compare: boolean
}

export const EMPTY: GraphContent = { series: [], hours: 24, draw: 'line', fit: false, stack: false, total: false }

const number = (s: string | null) => (s !== null && /^\d{1,12}$/.test(s) ? Number(s) : null)

export function readView(params: URLSearchParams, saved: SavedGraph[] = []): View {
  const id = number(params.get('graph'))
  const start = saved.find((g) => g.id === id)?.content ?? EMPTY
  const flag = (key: 'fit' | 'stack' | 'total') => (params.has(key) ? params.get(key) === '1' : start[key])
  const from = number(params.get('from'))
  const to = number(params.get('to'))
  const draw = params.get('draw')
  const ids = params.get('values')
  const hours = number(params.get('hours'))
  return {
    host: number(params.get('host')),
    saved: id,
    content: {
      series: ids === null ? start.series : [...new Set(ids.split(',').flatMap((n) => number(n) ?? []))].slice(0, MAX_VALUES),
      hours: hours && hours <= 9600 ? hours : start.hours,
      draw: draw === 'line' || draw === 'area' ? draw : start.draw,
      fit: flag('fit'),
      stack: flag('stack'),
      total: flag('total'),
    },
    between: from !== null && to !== null && to > from && to - from <= 9600 * 3600 ? [from, to] : null,
    spans: params.get('spans') !== '0',
    compare: params.get('compare') === '1',
  }
}

/** Only what differs from the saved graph, so its link stays short. */
export function writeView(view: View, saved: SavedGraph[] = []): URLSearchParams {
  const start = saved.find((g) => g.id === view.saved)?.content ?? EMPTY
  const p = new URLSearchParams()
  const c = view.content
  if (view.host !== null) p.set('host', String(view.host))
  if (view.saved !== null) p.set('graph', String(view.saved))
  if (c.series.join() !== start.series.join()) p.set('values', c.series.join())
  if (view.between) {
    p.set('from', String(view.between[0]))
    p.set('to', String(view.between[1]))
  } else if (c.hours !== start.hours) p.set('hours', String(c.hours))
  if (c.draw !== start.draw) p.set('draw', c.draw)
  for (const key of ['fit', 'stack', 'total'] as const) if (c[key] !== start[key]) p.set(key, c[key] ? '1' : '0')
  if (!view.spans) p.set('spans', '0')
  if (view.compare) p.set('compare', '1')
  return p
}

export const same = (a: GraphContent, b: GraphContent) =>
  a.series.join() === b.series.join() && a.hours === b.hours && a.draw === b.draw && a.fit === b.fit && a.stack === b.stack && a.total === b.total
