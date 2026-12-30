import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { Severity } from './host'

export interface TriggerFields {
  /** Name of the service it is shown under; empty for the host. */
  service: string
  name: string
  expression: string
  recovery: string | null
  severity: Severity
  enabled: boolean
  /** People may close its problem. */
  manual_close: boolean
}

export interface Trigger extends TriggerFields {
  id: number
  status: {
    firing: boolean
    unknown: boolean
    since: string | null
    last_eval: string
    output: string
    calls: Array<{ call: string; value: number | null }>
  } | null
}

export const useTriggers = (host: number) =>
  useQuery({
    queryKey: ['host', host, 'triggers'],
    queryFn: ({ signal }) => api<Trigger[]>('GET', `/hosts/${host}/triggers`, undefined, signal),
    meta: LIVE,
    // Looked at every 30 s; what they saw is no change that is announced.
    refetchInterval: 30_000,
  })

export interface MetricFound {
  metric: string
  service: string | null
}

export interface CheckAnswer {
  ok: boolean
  error: { at: number; message: string } | null
  metrics: MetricFound[]
}

export interface TestAnswer {
  evaluations: number
  times_fired: number
  firing_seconds: number
  unknown_seconds: number
  periods: Array<{ opened: string; opened_with: string; cleared: string | null; cleared_with: string | null }>
  more: boolean
}

export interface Metric {
  service: string
  metric: string
  instance: string
  unit: string
}

export const SEVERITIES: Array<{ value: Severity; label: string }> = [
  { value: 'information', label: 'Information' },
  { value: 'warning', label: 'Warning' },
  { value: 'average', label: 'Average' },
  { value: 'high', label: 'High' },
  { value: 'disaster', label: 'Disaster' },
]

/** A metric as an expression names it, quoted when it has to be. */
export function metricText(m: Pick<Metric, 'metric' | 'instance'>): string {
  if (!m.instance) return m.metric
  const plain = /^[\w./:-]+$/.test(m.instance)
  return `${m.metric}[${plain ? m.instance : `"${m.instance.replaceAll('\\', '\\\\').replaceAll('"', '\\"')}"`}]`
}

/** Each name once, and where it is measured. */
export function metricNames(metrics: Metric[]): Array<{ text: string; from: string }> {
  const names = new Map<string, string[]>()
  for (const m of metrics) {
    const text = metricText(m)
    names.set(text, [...(names.get(text) ?? []), `${m.service || 'Host check'}${m.unit && ` (${m.unit})`}`])
  }
  return [...names].map(([text, from]) => ({ text, from: from.join(', ') }))
}

/** An expression around its mistake: before, the spot, after. */
export function splitAt(text: string, at: number): [string, string, string] {
  const chars = [...text]
  return [chars.slice(0, at).join(''), chars[at] ?? ' ', chars.slice(at + 1).join('')]
}

/** 5400 -> "1 h 30 min". */
export function span(seconds: number): string {
  if (seconds < 60) return `${Math.round(seconds)} s`
  const minutes = Math.round(seconds / 60)
  const [d, h, m] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60), minutes % 60]
  return [d && `${d} d`, h && `${h} h`, !d && m && `${m} min`].filter(Boolean).join(' ')
}
