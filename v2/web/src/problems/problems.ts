import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Severity } from '../host/host'
import { SEVERITIES } from '../host/triggers'
import { listQuery, type ListState } from '../list/list-state'
import { LIVE } from '../live/live'
import type { PageOf, SiteRef } from '../status/types'
import type { SortState } from '../ui'
import { NO_ANSWER, wrong } from './says'

/** A problem, as `/problems` gives it. */
export interface Problem {
  id: number
  host: { id: number; name: string }
  /** Of an outside service, and it does not look like our side. */
  outside: boolean
  /** The host is gone; its problems are kept under its old name. */
  host_deleted: boolean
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
  /** The planned work its host or service is in now. */
  downtime: { id: number; until: string } | null
  /** What causes it; nobody is told about a symptom. */
  root: { id: number; host: { id: number; name: string } } | null
  /** Open problems this one causes. */
  symptoms: number
  /** Hosts that cannot be reached because of it. */
  hosts_cut_off: number
  ticket: { number: string; url: string | null } | null
  /** It is over, but its ticket waits for someone to say what fixed it. */
  needs_fix: boolean
  /** What fixed it, as a person wrote. */
  fix: string | null
  comments: number
  /** Its trigger allows closing it by hand. */
  manual_close: boolean
}

export interface ProblemPage extends PageOf<Problem> {
  /** How many match per severity, leaving out the severity filter. */
  severities: Partial<Record<Severity, number>>
  /** How many of these are of outside services. */
  outside: Partial<Record<Severity, number>>
}

/** Worst first. */
export const WORST_FIRST = [...SEVERITIES].reverse()

type Titled = Pick<Problem, 'service' | 'trigger'> & Partial<Pick<Problem, 'output'>>

/** Only the agent is known to be stopped; the server itself may well run. The
 * words are those of `silence.rs`. */
export const agentStopped = (p: Titled) => !p.service && !p.trigger && !!p.output?.startsWith('Someone stopped the agent on the host.')

/** "3 servers of HQ are running at Annex": servers that run at another site,
 * which says more than the names of the host and check that carry it. Null for
 * any other problem. The rule is that of `moved.rs`. */
export function movedTitle(p: Titled): string | null {
  const site = /^Running at (.+)$/s.exec(p.service)?.[1]
  if (!site || p.trigger) return null
  const says = ` running at ${site}`
  const at = p.output?.indexOf(says) ?? -1
  return at < 0 ? null : (p.output ?? '').slice(0, at + says.length)
}

/** What is wrong, in a few words; the host is named beside it. */
export function problemTitle(p: Titled): string {
  const moved = movedTitle(p)
  if (moved) return moved
  if (p.trigger) return p.service ? `${p.service}: ${p.trigger}` : p.trigger
  if (p.service) return wrong(p.service, p.output ?? '') ?? p.service
  return agentStopped(p) ? 'The agent was stopped' : 'Host is down'
}

export const PROBLEM_FILTERS = ['q', 'severity', 'folder_id', 'tag', 'state', 'acked', 'suppressed', 'symptoms', 'outside', 'host_id'] as const
export const PROBLEM_SORTS = ['severity', 'opened', 'host', 'duration']
export type ProblemFilter = (typeof PROBLEM_FILTERS)[number]

/** History opens with the newest first. Otherwise the API's own order: open
 * ones first, the worst on top. */
export const usualSort = (f: Record<ProblemFilter, string>): SortState | null => (f.state === 'closed' ? { key: 'opened', dir: 'desc' } : null)

/** The same with the host in it, for a page of its own. */
export function fullTitle(p: Titled, host: string): string {
  const moved = movedTitle(p)
  if (moved) return moved
  if (agentStopped(p)) return `The agent on ${host} was stopped`
  const title = problemTitle(p)
  if (title === NO_ANSWER) return `${host} doesn't answer ping`
  return p.trigger || p.service ? `${host}: ${title}` : `${host} is down`
}

/** What else a problem explains; only when it does. */
export const causes = (p: Pick<Problem, 'symptoms' | 'hosts_cut_off'>) => `root cause of ${(p.symptoms + p.hosts_cut_off).toLocaleString('en-US')} more`

/** The API's query for what the page shows. In the address, `state` is empty
 * (open, and those that need a fix note), `recent` (the last 24 hours) or `closed`; `acked=no` leaves out
 * acknowledged ones; suppressed ones and symptoms of other problems show only
 * with `suppressed=yes` and `symptoms=yes`. */
export function problemQuery(s: ListState<ProblemFilter>): string {
  const { state, acked, suppressed, symptoms, outside, ...rest } = s.filters
  const out = new URLSearchParams(listQuery({ ...s, filters: rest, sort: s.sort ?? usualSort(s.filters) }))
  if (state === 'recent') {
    out.set('state', 'all')
    out.set('hours', '24')
  } else out.set('state', state === 'closed' ? 'closed' : 'unfinished')
  if (acked === 'no') out.set('acked', 'false')
  if (state !== 'closed' && suppressed !== 'yes') out.set('suppressed', 'false')
  if (state !== 'closed' && symptoms !== 'yes') out.set('symptoms', 'false')
  if (outside === 'no') out.set('outside', 'false')
  // History is in the order of time; the others have a group of their own.
  else if (state !== 'closed') out.set('own_first', 'true')
  return out.toString()
}

/** How many match of outside services, with the severities chosen. */
export function outsideTotal(page: ProblemPage, severity: string | undefined): number {
  const chosen = severity ? severity.split(',') : null
  return Object.entries(page.outside).reduce((n, [s, count]) => n + (!chosen || chosen.includes(s) ? count : 0), 0)
}

/** Open problems per severity that need someone: without suppressed ones,
 * symptoms and planned work, which the Problems page does list. Those of
 * outside services are counted apart. */
export function useOpenCounts() {
  return useQuery({
    queryKey: ['problems', 'counts'],
    queryFn: ({ signal }) => api<ProblemPage>('GET', '/problems?suppressed=false&symptoms=false&in_downtime=false&limit=1', undefined, signal),
    select: ({ severities, outside }) => ({
      own: Object.fromEntries(WORST_FIRST.map(({ value }) => [value, (severities[value] ?? 0) - (outside[value] ?? 0)])),
      outside: Object.values(outside).reduce((a, b) => a + b, 0),
    }),
    meta: LIVE,
  })
}

/** What people do with problems; the names are the API's. */
export type ProblemAction = 'acknowledge' | 'unacknowledge' | 'comment' | 'close' | 'severity' | 'suppress' | 'unsuppress' | 'ticket' | 'open_ticket'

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

/** An entry of a problem's timeline. */
export interface ProblemEvent {
  id: number
  at: string
  kind: string
  /** Null for Sentinel itself. */
  by: string | null
  text: string
  detail: Record<string, unknown>
}

const word = (severity: unknown) => SEVERITIES.find((s) => s.value === severity)?.label ?? String(severity)

/** Who was told, by which action, and how often so far. */
function alertTitle(d: Record<string, unknown>): string {
  if (d.ticket) return `No ticket was opened by ${String(d.action)}`
  const people = (Array.isArray(d.people) ? d.people : []) as Array<{ name: string; channels: string[] }>
  if (people.length === 0) return `Nobody was told by ${String(d.action)}`
  const who = people.map((p) => `${p.name} (${p.channels.join(', ')})`).join(', ')
  if (d.recovery) return `Told that it is over: ${who}`
  return `${String(d.action)} told ${who}${Number(d.times) > 1 ? `, ${Number(d.times)} times` : ''}`
}

/** What happened, in a few words; `text` is what the check or person said. */
export function eventTitle(e: ProblemEvent): string {
  const by = e.by ? ` by ${e.by}` : ''
  switch (e.kind) {
    case 'opened':
      return 'Problem opened'
    case 'closed':
      return `Problem closed${by}`
    case 'severity':
      return `Severity from ${word(e.detail.from)} to ${word(e.detail.to)}${by}`
    case 'acknowledged':
      return `Acknowledged${by}`
    case 'unacknowledged':
      return e.by ? `Acknowledgement taken back${by}` : 'Acknowledgement ended: the state changed'
    case 'comment':
      return e.detail.fixed ? `What fixed it${by && `, ${by.trim()}`}` : `Comment${by}`
    case 'suppressed':
      return `Suppressed${by}`
    case 'unsuppressed':
      return `No longer suppressed${by && `, ${by.trim()}`}`
    case 'symptom':
      return typeof e.detail.host === 'string' ? `Caused by a problem on ${e.detail.host}` : 'Caused by another problem'
    case 'cause_over':
      return 'What caused it is over'
    case 'moved':
      return `${String(e.detail.host)} moved there too`
    case 'moved_back':
      return `${String(e.detail.host)} is back`
    case 'ticket':
      if (e.detail.failed && e.detail.again) return e.detail.ticket ? `Ticket ${String(e.detail.ticket)} is not up to date yet` : 'A ticket could not be opened yet'
      if (e.detail.failed) return e.detail.ticket ? `Ticket ${String(e.detail.ticket)} could not be kept up to date` : 'A ticket could not be opened'
      if (e.detail.waits) return `Ticket ${String(e.detail.ticket)} waits for what fixed it`
      if (e.detail.report) return `Ticket ${String(e.detail.ticket)} was closed with a report`
      if (e.detail.closed) return `Ticket ${String(e.detail.ticket)} was closed at the service desk`
      return e.detail.ticket ? `Ticket ${String(e.detail.ticket)}${by}` : `Ticket removed${by}`
    case 'alert':
      return alertTitle(e.detail)
    case 'alert_failed':
      return `${String(e.detail.channel)} to ${String(e.detail.person)} could not be delivered`
    default:
      return `${e.kind.charAt(0).toUpperCase()}${e.kind.slice(1).replaceAll('_', ' ')}${by}`
  }
}

/** How far back a graph goes to show how it began; null when that is longer
 * ago than graphs reach. */
export function graphHours(opened: string, now: number): number | null {
  const ago = (now - Date.parse(opened)) / HOUR
  return [6, 24, 168, 720].find((h) => ago < h * 0.9) ?? null
}
