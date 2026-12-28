import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { SERVICE_STATES, type StateLook } from '../status/states'
import { count } from '../system/health'

/** `GET /surveillance`. */
export interface Surveillance {
  sites: Site[]
  /** Servers by role. */
  servers: Cell[]
}

export interface Site {
  /** Null: hosts outside every site. */
  id: number | null
  name: string | null
  cells: Cell[]
  /** Every host is in downtime, at least until then. */
  downtime_until: string | null
}

export type CellState = 'critical' | 'warning' | 'unknown' | 'pending' | 'ok' | 'downtime'

export interface Cell {
  /** The tag choice its hosts have. */
  tag: number | null
  name: string | null
  hosts: number
  /** Hosts that are not well. */
  bad: number
  state: CellState
}

const DOWNTIME: StateLook = { icon: '☾', word: 'DOWNTIME', name: 'In downtime', tone: 'muted' }
export const look = (state: CellState): StateLook => (state === 'downtime' ? DOWNTIME : SERVICE_STATES[state])

const WORST: CellState[] = ['critical', 'warning', 'unknown', 'pending', 'ok', 'downtime']

export const worst = (cells: Cell[]): CellState => WORST.find((s) => cells.some((c) => c.state === s)) ?? 'ok'

/** Sites that need a look come first: a wall cannot be scrolled. Within a
 * state they keep the server's order. */
export const byNeed = (sites: Site[]): Site[] => [...sites].sort((a, b) => WORST.indexOf(worst(a.cells)) - WORST.indexOf(worst(b.cells)))

/** "4 / 18", or how many there are when all are well. */
export const cellCount = (c: Cell): string => (c.bad > 0 ? `${c.bad} / ${c.hosts}` : String(c.hosts))

/** The hosts of a cell, in the Hosts list. */
export function hostsOf(c: Cell, site: number | null = null): string {
  const q = new URLSearchParams()
  if (site !== null) q.set('folder_id', String(site))
  if (c.tag !== null) q.set('tag', String(c.tag))
  return `/hosts?${q}`
}

/** The same in words. */
export const inWords = (c: Cell) => `${c.name ?? 'Other'}: ${c.bad > 0 ? `${c.bad} of ${count(c.hosts, 'host')} need a look, the worst is ${look(c.state).name.toLowerCase()}` : `${count(c.hosts, 'host')}, ${look(c.state).name.toLowerCase()}`}`

/** `every`: ask that often even when nothing changes. */
export const useSurveillance = (every: number | false = false) =>
  useQuery({ queryKey: ['surveillance'], queryFn: ({ signal }) => api<Surveillance>('GET', '/surveillance', undefined, signal), meta: LIVE, refetchInterval: every })
