// Answers of /api/v2/status.
import type { HostTag } from '../tags/host-tags'
import type { HostState, ServiceState } from './states'

export interface PageOf<T> {
  items: T[]
  /** How many match in all, not only on this page. */
  total: number
}

export interface SiteRef {
  id: number
  name: string
}

export interface ServiceCounts {
  total: number
  critical: number
  warning: number
  unknown: number
  pending: number
}

export interface HostStatus {
  id: number
  name: string
  address: string | null
  dns_name: string | null
  folder_id: number
  site: SiteRef | null
  state: HostState
  soft: boolean
  since: string | null
  last_check: string | null
  output: string
  services: ServiceCounts
  /** It is the Sentinel server itself. */
  is_sentinel: boolean
  /** Somebody else runs it; it is on the page Outside services. */
  outside: boolean
  /** Planned work: checks go on, nobody is told. */
  in_downtime: boolean
  /** False: it is checked, but nobody is told about its problems. */
  alerts: boolean
  /** Those people set, on it or on a folder above it. */
  tags: HostTag[]
  labels: string[]
  /** The device's own web page. */
  web_link: string | null
  /** Rows in its group on all pages, when grouped. */
  group_total: number | null
}

export interface ServiceStatus {
  id: number
  name: string
  kind: string
  host: { id: number; name: string }
  in_downtime: boolean
  site: SiteRef | null
  state: ServiceState
  soft: boolean
  since: string | null
  last_check: string | null
  output: string
  group_total: number | null
}

export interface GraphData {
  /** Epoch seconds. */
  from: number
  to: number
  series: GraphSeries[]
}

export interface GraphSeries {
  metric: string
  instance: string
  unit: string
  points: Array<[at: number, value: number]>
}
