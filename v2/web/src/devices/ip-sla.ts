import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { isWatched, type Watchable } from './watching'

/** Something a Cisco device measures by itself. */
export interface SlaOperation extends Watchable {
  name: string
  says: string
  kind: string | null
  target: string | null
  every_seconds: number | null
  rtt_ms: number | null
  jitter_ms: number | null
  loss_pct: number | null
  mos: number | null
  since: number | null
  day: Array<[at: number, ms: number]>
}

/** A QoS class on a port. */
export interface QosClass extends Watchable {
  instance: string
  port: string
  port_id: number | null
  description: string | null
  direction: 'in' | 'out'
  class: string
  bps: number | null
  dropped_pct: number | null
  status: string | null
  day: Array<[at: number, bps: number]>
}

export const useIpSla = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'ip-sla'], queryFn: ({ signal }) => api<SlaOperation[]>('GET', `/hosts/${host}/ip-sla`, undefined, signal), meta: LIVE })

export const useQos = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'qos'], queryFn: ({ signal }) => api<{ classes: QosClass[]; more: boolean }>('GET', `/hosts/${host}/qos`, undefined, signal), meta: LIVE })

export type Look = 'ok' | 'warn' | 'bad' | 'none'

const SLOW = ['Over its threshold', 'The one before was still running', 'Not sent, the device was too busy']

/** How it went, as the device says it. */
export function lookOf({ says }: Pick<SlaOperation, 'says'>): Look {
  if (says === 'OK') return 'ok'
  if (says === 'Not running' || says === 'No result yet') return 'none'
  return SLOW.includes(says) ? 'warn' : 'bad'
}

export const failing = (all: SlaOperation[]) => all.filter((o) => isWatched(o) && ['warn', 'bad'].includes(lookOf(o))).length

export const dropping = (all: QosClass[]) => all.filter((c) => isWatched(c) && c.status !== null && c.status !== 'OK').length

/** 0.004 is not nothing. */
export const percent = (n: number) => (n > 0 && n < 0.1 ? '<0.1%' : `${n.toFixed(1).replace(/\.0$/, '')}%`)
