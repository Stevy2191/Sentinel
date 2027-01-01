import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { formatValue, metricName } from '../status/graph'
import type { DeviceValue } from './ports'

/** Something of a device that can be watched, and what became of it. */
export interface DeviceOffer {
  /** Of a check of it: read over SNMP, reported by the host's agent, or said
   * by a media server or a hypervisor. */
  kind: 'snmp' | 'agent' | 'media' | 'virt'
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

type Key = Pick<DeviceOffer, 'kind' | 'metric' | 'instance'>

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
  const key = ({ kind, metric, instance }: Key): Key => ({ kind, metric, instance })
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
  { title: 'CPU, memory and storage', is: /^(cpu|memory|storage|swap|load|disk)/ },
  { title: 'Containers', is: /^containers?_/ },
  { title: 'Services', is: /^services?_/ },
  { title: 'Files and folders', is: /^file_/ },
  { title: 'Scheduled jobs', is: /^job_/ },
  { title: 'Media server', is: /^media_/ },
  { title: 'Hypervisor', is: /^virt_/ },
  { title: 'Programs', is: /^program_/ },
  { title: 'Log files', is: /^log_/ },
  { title: 'Updates', is: /^(updates_|restart_needed)/ },
  { title: 'Scripts', is: /^script_/ },
  { title: 'Network', is: /^network_/ },
  { title: 'Environment and parts', is: /^(temperature|fan|part_|voltage|current|humidity|watts|airflow)/ },
  { title: 'Media server', is: /^media_/ },
]
const OTHER = 'Other'
export const GROUP_TITLES = [...GROUPS.map((g) => g.title), OTHER]
const groupOf = (metric: string) => GROUPS.find((g) => g.is.test(metric))?.title ?? OTHER

/** Everything the device tells, but its ports: those have a tab of their own. */
export function factsOf(values: DeviceValue[], offers: DeviceOffer[]): Fact[] {
  const id = (k: Pick<Key, 'metric' | 'instance'>) => `${k.metric} ${k.instance}`
  const read = new Map(values.filter((v) => !v.metric.startsWith('port.')).map((v) => [id(v), v]))
  const offered = new Set(offers.map(id))
  return [
    ...offers.map((o) => ({ key: `${o.kind} ${id(o)}`, metric: o.metric, name: o.name, group: groupOf(o.metric), value: read.get(id(o)), offer: o })),
    ...[...read].filter(([key]) => !offered.has(key)).map(([key, v]) => ({ key, metric: v.metric, name: metricName({ metric: v.metric, instance: v.label || v.instance }), group: groupOf(v.metric), value: v, offer: undefined })),
  ]
}

export const nowText = (v: DeviceValue | undefined) => v?.text ?? (v?.value == null ? '—' : formatValue(v.value, v.unit))

/** `36 to 41 °C`. */
export function rangeText(v: DeviceValue | undefined): string {
  if (!v || v.text !== null || v.low === null || v.high === null) return '—'
  const [low, high] = [formatValue(v.low, v.unit), formatValue(v.high, v.unit)]
  return low === high ? low : `${low} to ${high}`
}
