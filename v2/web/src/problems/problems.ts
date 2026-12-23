import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Severity } from '../host/host'
import { listQuery, type ListState } from '../list/list-state'
import { LIVE } from '../live/live'
import type { PageOf, SiteRef } from '../status/types'

/** A problem, as `/problems` gives it. */
export interface Problem {
  id: number
  host: { id: number; name: string }
  site: SiteRef | null
  /** Empty for the host itself. */
  service: string
  service_id: number | null
  /** Empty for the check's own state. */
  trigger: string
  trigger_id: number | null
  /** The check's state now; null for a trigger's problem and closed ones. */
  state: string | null
  severity: Severity
  /** The check's own, when a person set another. */
  check_severity: Severity | null
  output: string
  opened_at: string
  closed_at: string | null
  close_note: string
  closed_by: string | null
  seconds: number
  times_fired: number
  fired_7d: number
  acknowledged: { at: string; by: string; sticky: boolean; stops_escalation: boolean; after_seconds: number } | null
  suppressed_until: string | null
  ticket: { number: string; url: string | null } | null
  comments: number
  /** Its trigger allows closing it by hand. */
  manual_close: boolean
}

export interface ProblemPage extends PageOf<Problem> {
  /** How many match per severity, leaving out the severity filter. */
  severities: Partial<Record<Severity, number>>
}

/** Worst first. */
export const SEVERITIES: Array<{ value: Severity; label: string }> = [
  { value: 'disaster', label: 'Disaster' },
  { value: 'high', label: 'High' },
  { value: 'average', label: 'Average' },
  { value: 'warning', label: 'Warning' },
  { value: 'information', label: 'Information' },
]

/** What is wrong, in a few words; the host is named beside it. */
export function problemTitle(p: Pick<Problem, 'service' | 'trigger'>): string {
  if (p.trigger) return p.service ? `${p.service}: ${p.trigger}` : p.trigger
  return p.service || 'Host is down'
}

export const PROBLEM_FILTERS = ['q', 'severity', 'folder_id', 'tag', 'state', 'acked', 'suppressed', 'host_id'] as const
export const PROBLEM_SORTS = ['severity', 'opened', 'host', 'duration']
export type ProblemFilter = (typeof PROBLEM_FILTERS)[number]

/** The API's query for what the page shows. In the address, `state` is empty
 * (open), `recent` (the last 24 hours) or `closed`; `acked=no` leaves out
 * acknowledged ones, and suppressed ones show only with `suppressed=yes`. */
export function problemQuery(s: ListState<ProblemFilter>): string {
  const { state, acked, suppressed, ...rest } = s.filters
  const out = new URLSearchParams(listQuery({ ...s, filters: rest }))
  if (state === 'recent') {
    out.set('state', 'all')
    out.set('hours', '24')
  } else if (state === 'closed') out.set('state', 'closed')
  if (acked === 'no') out.set('acked', 'false')
  if (state !== 'closed' && suppressed !== 'yes') out.set('suppressed', 'false')
  return out.toString()
}

/** Open problems per severity, without the suppressed ones: what the
 * Problems page shows before anyone filters it. */
export function useOpenCounts() {
  return useQuery({
    queryKey: ['problems', 'counts'],
    queryFn: ({ signal }) => api<ProblemPage>('GET', '/problems?suppressed=false&limit=1', undefined, signal),
    select: (p) => p.severities,
    meta: LIVE,
  })
}

/** What people do with problems; the names are the API's. */
export type ProblemAction = 'acknowledge' | 'unacknowledge' | 'comment' | 'close' | 'severity' | 'suppress' | 'unsuppress' | 'ticket'

export interface ActionResult {
  changed: number[]
  skipped: Array<{ id: number; reason: string }>
}

/** "2 left alone: It is already closed." One line per reason. */
export function skippedText(skipped: ActionResult['skipped']): string {
  const reasons = new Map<string, number>()
  for (const { reason } of skipped) reasons.set(reason, (reasons.get(reason) ?? 0) + 1)
  return [...reasons].map(([reason, n]) => `${n} left alone: ${reason}`).join(' ')
}

const HOUR = 3_600_000

/** How long to keep a problem quiet; the last choice is a time of your own. */
export const QUIET_FOR = [
  { value: '1', label: '1 hour' },
  { value: '4', label: '4 hours' },
  { value: '24', label: '1 day' },
  { value: '168', label: '1 week' },
  { value: 'until', label: 'Until a time I choose' },
]

/** The moment `hours` from now, for the API. */
export const hoursFrom = (now: number, hours: string) => new Date(now + Number(hours) * HOUR).toISOString()
