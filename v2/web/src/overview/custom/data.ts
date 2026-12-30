import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../../api/client'
import { LIVE } from '../../live/live'
import type { HostTotals, ServiceTotals } from '../figures'
import { hostParts, serviceParts, type Part, type PartTone } from '../parts'
import { useSavedGraphs } from '../../graphs/graphs'
import { titleOf, type OverviewPage, type PageBox } from './boxes'

export interface Group {
  /** The site's folder; null for kinds, and outside every site. */
  id: number | null
  name: string | null
  states: Record<string, number>
}

export interface NamedItem {
  host: { id: number; name: string }
  service: string | null
  service_id: number | null
  state: string
  output: string
  since: string | null
}

export interface Troubles {
  at: string
  critical: number
  warning: number
  unknown: number
}

export interface Closest {
  host: { id: number; name: string }
  service: string
  service_id: number
  metric: string
  value: number
  unit: string
  limit: number
  below: boolean
  percent: number
}

export interface MapSite {
  id: number | null
  name: string | null
  hosts: Array<{ id: number; name: string; cells: string }>
}

/** What the server sends about hosts or services; null is not asked for. */
export interface BoxParts {
  counts: { states: Record<string, number>; sites: Group[]; kinds: Group[] } | null
  names: { items: NamedItem[]; total: number } | null
  day: Troubles[] | null
  week: Troubles[] | null
  limits: Closest[] | null
  map: MapSite[] | null
}

export interface BoxesData {
  hosts: BoxParts
  services: BoxParts
}

/** `asked` is what `needs()` says. */
export const useBoxes = (asked: string, site: string) =>
  useQuery({
    enabled: asked !== '',
    queryKey: ['overview', 'boxes', asked, site],
    queryFn: ({ signal }) => api<BoxesData>('GET', `/overview/boxes?${asked}${site && `&folder_id=${site}`}`, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
    // Values change without any news.
    refetchInterval: 60_000,
  })

const PAGES = ['overview-pages']

export const usePages = () => useQuery({ queryKey: PAGES, queryFn: ({ signal }) => api<OverviewPage[]>('GET', '/overview/pages', undefined, signal) })

export type Draft = Pick<OverviewPage, 'name' | 'shared' | 'boxes'>

const sent = ({ show, style, x, y, w, h, text, graph }: PageBox): PageBox => ({ show, style, x, y, w, h, ...(text && { text }), ...(graph !== undefined && { graph }) })

export function useSavePage() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, name, shared, boxes }: Draft & { id: number | null }) => api<OverviewPage>(id === null ? 'POST' : 'PUT', `/overview/pages${id === null ? '' : `/${id}`}`, { name, shared, boxes: boxes.map(sent) }),
    onSuccess: (page) => {
      client.setQueryData<OverviewPage[]>(PAGES, (all = []) => (all.some((p) => p.id === page.id) ? all.map((p) => (p.id === page.id ? page : p)) : [...all, page]))
      return client.invalidateQueries({ queryKey: PAGES })
    },
  })
}

export function useDeletePage() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: number) => api('DELETE', `/overview/pages/${id}`),
    onSettled: () => client.invalidateQueries({ queryKey: PAGES }),
  })
}

export interface Split {
  good: number
  all: number
  /** Those that are not fine, the worst first. */
  rest: Array<Part & { n: number }>
  /** Those that are in trouble; planned work and pauses are not. */
  bad: Array<Part & { n: number }>
}

const CALM: PartTone[] = ['ok', 'brand', 'muted']

/** Totals as a box shows them. */
export function split(topic: string, states: Record<string, number>, at = ''): Split {
  const parts = topic === 'hosts' ? hostParts(states as HostTotals, at) : serviceParts(states as ServiceTotals, at)
  const there = parts.filter((p): p is Part & { n: number } => (p.n ?? 0) > 0)
  const rest = there.filter((p) => p.tone !== 'ok')
  return { good: parts[0]?.n ?? 0, all: there.reduce((n, p) => n + p.n, 0), rest, bad: rest.filter((p) => !CALM.includes(p.tone)) }
}

export const sum = (parts: Array<{ n: number }>) => parts.reduce((n, p) => n + p.n, 0)

/** "Switch" -> "Switches", for the kinds that Sentinel names; a name that
 * people gave stays. */
export function kindName(name: string | null, topic: string): string {
  if (!name) return 'Other'
  if (topic !== 'hosts') return name
  if (/(switch)$/i.test(name)) return `${name}es`
  if (/^UPS$/.test(name)) return 'UPSes'
  return /(server|device|printer|website|name|certificate|port|record|job|router|firewall|phone|camera|controller|access point|hypervisor)$/i.test(name) ? `${name}s` : name
}

/** The hours of the past week as days, the oldest first: a cell for each hour
 * of the day, null where it is not in the week. */
export function weekDays(steps: Troubles[], zone: string): Array<{ day: string; hours: Array<Troubles | null> }> {
  const parts = new Intl.DateTimeFormat('en-US', { timeZone: zone, weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', hourCycle: 'h23' })
  const days = new Map<string, Array<Troubles | null>>()
  for (const step of steps) {
    const get = Object.fromEntries(parts.formatToParts(new Date(step.at)).map((p) => [p.type, p.value]))
    const key = `${get.weekday} ${get.month} ${get.day}`
    const hours = days.get(key) ?? Array.from({ length: 24 }, () => null)
    hours[Number(get.hour)] = step
    days.set(key, hours)
  }
  return [...days].map(([day, hours]) => ({ day, hours })).slice(-7)
}

/** What boxes are called; a saved graph has its own name. */
export function useTitles() {
  const graphs = useSavedGraphs().data
  return (box: Pick<PageBox, 'show' | 'style' | 'graph'>) => (box.show === 'graph' && graphs?.find((g) => g.id === box.graph)?.name) || titleOf(box)
}
