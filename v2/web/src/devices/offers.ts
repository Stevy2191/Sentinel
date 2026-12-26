import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { formatValue, metricName } from '../status/graph'
import type { DeviceValue } from './ports'

/** Something of a device that can be watched, and what became of it. */
export interface DeviceOffer {
  metric: string
  instance: string
  name: string
  status: 'watched' | 'new' | 'ignored' | 'gone' | 'available'
  service_id: number | null
  gone_at: number | null
  ignored: { by: string; at: number; reason: string } | null
}

export interface DeviceOffers {
  offers: DeviceOffer[]
  /** Checks of what is not there any more. */
  gone: Array<{ service_id: number; name: string; since: number }>
}

type Key = Pick<DeviceOffer, 'metric' | 'instance'>

export interface Decision {
  watch?: Key[]
  ignore?: Key[]
  reason?: string
  restore?: Key[]
}

const path = (host: number) => `/hosts/${host}/offers`

export const useOffers = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'offers'], queryFn: ({ signal }) => api<DeviceOffers>('GET', path(host), undefined, signal), meta: LIVE })

export function useDecide(host: number) {
  const client = useQueryClient()
  const key = ({ metric, instance }: Key): Key => ({ metric, instance })
  return useMutation({
    mutationFn: ({ watch = [], ignore = [], restore = [], reason = '' }: Decision) => api('POST', path(host), { watch: watch.map(key), ignore: ignore.map(key), restore: restore.map(key), reason }),
    onSuccess: () => client.invalidateQueries(),
  })
}

/** One line of All data: a value, what a check of it could be, or both. */
export interface Fact {
  key: string
  metric: string
  name: string
  group: string
  value: DeviceValue | undefined
  offer: DeviceOffer | undefined
}

const GROUPS: Array<{ title: string; is: RegExp }> = [
  { title: 'VPN tunnels', is: /^tunnel_/ },
  { title: 'IP SLA', is: /^sla_/ },
  { title: 'QoS', is: /^qos_/ },
  { title: 'Printer', is: /^(printer_|supply_|page_count)/ },
  { title: 'Power and battery', is: /^(battery|power|ups|input_|output_|self_test|outlet)/ },
  { title: 'CPU, memory and storage', is: /^(cpu|memory|storage|load|disk)/ },
  { title: 'Environment and parts', is: /^(temperature|fan|part_|voltage|current|humidity|watts|airflow)/ },
]
const OTHER = 'Other'
export const GROUP_TITLES = [...GROUPS.map((g) => g.title), OTHER]
const groupOf = (metric: string) => GROUPS.find((g) => g.is.test(metric))?.title ?? OTHER

/** Everything the device tells, but its ports: those have a tab of their own. */
export function factsOf(values: DeviceValue[], offers: DeviceOffer[]): Fact[] {
  const id = (k: Key) => `${k.metric} ${k.instance}`
  const read = new Map(values.filter((v) => !v.metric.startsWith('port.')).map((v) => [id(v), v]))
  const offered = new Map(offers.map((o) => [id(o), o]))
  return [...new Set([...offered.keys(), ...read.keys()])].map((key) => {
    const [value, offer] = [read.get(key), offered.get(key)]
    const { metric, instance } = (offer ?? value) as Key
    return { key, metric, name: offer?.name ?? metricName({ metric, instance: value?.label || instance }), group: groupOf(metric), value, offer }
  })
}

export const nowText = (v: DeviceValue | undefined) => v?.text ?? (v?.value == null ? '—' : formatValue(v.value, v.unit))

/** `36 to 41 °C`. */
export function rangeText(v: DeviceValue | undefined): string {
  if (!v || v.text !== null || v.low === null || v.high === null) return '—'
  const [low, high] = [formatValue(v.low, v.unit), formatValue(v.high, v.unit)]
  return low === high ? low : `${low} to ${high}`
}
