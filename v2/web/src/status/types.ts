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
  /** The site it runs at, when that is another than its own. */
  runs_at: SiteRef | null
  /** What it is, in a word or two: "Server". */
  kind: string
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
  /** Its last 24 hours, when asked for; null when nothing tells whether it is up. */
  day: HostDay | null
  /** Rows in its group on all pages, when grouped. */
  group_total: number | null
}

export type NotUp = 'down' | 'unreachable' | 'planned' | 'paused' | 'unwatched'

/** A host's last 24 hours: it was up whenever no stretch says otherwise. Times are epoch seconds. */
export interface HostDay {
  from: number
  to: number
  /** Null when it was not watched at all. */
  up_pct: number | null
  stretches: Array<{ state: NotUp; from: number; to: number }>
}

export interface ServiceStatus {
  id: number
  name: string
  kind: string
  /** Sentinel adds and removes it: nobody edits or deletes it. */
  automatic: boolean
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
