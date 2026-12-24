import { DAY_NAMES, daysText, type Day } from '../settings/time-periods'
import { formatTime } from '../time/format'
import { fromZoned, toZoned } from '../time/zoned'
import type { Downtime, TargetView } from './downtime'

export type Repeats = 'daily' | 'weekly' | 'monthly'

/** A downtime that comes back. What it makes are ordinary downtimes. */
export interface Series {
  id: number
  state: 'active' | 'upcoming' | 'ended'
  reason: string
  repeats: Repeats
  days: Day[]
  /** Monthly: 1 to 4, or -1 for the last. */
  week: number | null
  /** "22:00". */
  from: string
  /** "24:00" is midnight; not after `from`: until then the next day. */
  to: string
  time_zone: string
  /** "2026-12-25". */
  first_day: string
  last_day: string | null
  by: string
  created_at: string
  ended_at: string | null
  ended_by: string | null
  active_id: number | null
  next: { day: string; starts_at: string; ends_at: string } | null
  targets: TargetView[]
  hosts: number
  services: number
  can_change: boolean
}

export interface CalendarEntry {
  /** Null: a time of a series that is more than a week away. */
  id: number | null
  series_id: number | null
  /** Names the time when skipping it. */
  series_day: string | null
  state: Downtime['state']
  starts_at: string
  ends_at: string
  reason: string
  by: string
  targets: TargetView[]
}

export interface Calendar {
  items: CalendarEntry[]
  more: boolean
}

export interface Summary {
  days: number
  downtimes: number
  problems: number
  told_after: number
}

const count = (n: number, one: string) => `${n.toLocaleString('en-US')} ${one}${n === 1 ? '' : 's'}`

/** "14 downtimes · 3 problems began in them · 1 was still open at the end and alerted then". */
export function summaryText(s: Summary): string {
  if (s.downtimes === 0) return 'No downtimes'
  const out = [count(s.downtimes, 'downtime')]
  if (s.problems > 0) out.push(`${count(s.problems, 'problem')} began in ${s.downtimes === 1 ? 'it' : 'them'}`)
  if (s.told_after > 0) out.push(`${s.told_after.toLocaleString('en-US')} ${s.told_after === 1 ? 'was' : 'were'} still open at the end and alerted then`)
  return out.join(' · ')
}

export const WEEKS: Array<[number, string]> = [
  [1, '1st'],
  [2, '2nd'],
  [3, '3rd'],
  [4, '4th'],
  [-1, 'Last'],
]

/** "Monthly, 2nd Tue". */
export function repeatText(s: Pick<Series, 'repeats' | 'days' | 'week'>): string {
  if (s.repeats === 'daily') return 'Daily'
  if (s.repeats === 'weekly') return `Weekly, ${daysText(s.days)}`
  const day = s.days[0]
  return `Monthly, ${WEEKS.find(([n]) => n === s.week)?.[1].toLowerCase() ?? ''} ${day ? DAY_NAMES[day] : ''}`
}

/** What a search finds it by, as the server does for the others. */
export function matches(s: Series, q: string): boolean {
  const text = q.trim().toLowerCase()
  return [s.reason, s.by, ...s.targets.map((t) => t.name)].some((x) => x.toLowerCase().includes(text))
}

/** A downtime that goes on or comes next. */
export interface Ahead {
  key: string
  now: boolean
  starts_at: string
  ends_at: string
  of: Downtime | Series
}

/** What goes on, then what comes next, the soonest first. A recurring one is
 * there with its next time only. */
export function ahead(downtimes: Downtime[], series: Series[]): Ahead[] {
  const single = downtimes.map((of): Ahead => ({ key: `one-${of.id}`, now: of.state === 'active', starts_at: of.starts_at, ends_at: of.ends_at, of }))
  const recurring = series.flatMap((of): Ahead[] => (of.next ? [{ key: `series-${of.id}`, now: false, starts_at: of.next.starts_at, ends_at: of.next.ends_at, of }] : []))
  const next = [...single.filter((a) => !a.now), ...recurring]
  return [...single.filter((a) => a.now), ...next.sort((a, b) => Date.parse(a.starts_at) - Date.parse(b.starts_at))]
}

/** Which rows of a list that has `first` rows before the server's own. */
export function split(page: number, size: number, first: number): { mine: [number, number]; offset: number; limit: number } {
  const start = (page - 1) * size
  const mine: [number, number] = [Math.min(start, first), Math.min(start + size, first)]
  return { mine, offset: Math.max(0, start - first), limit: size - (mine[1] - mine[0]) }
}

const pad = (n: number) => String(n).padStart(2, '0')
const DAY = 86_400_000

/** "2026-12", for a moment. */
export const monthOf = (at: Date, zone: string): string => toZoned(at.toISOString(), zone).slice(0, 7)

export const isMonth = (s: string | null): s is string => /^(20\d\d|21\d\d)-(0[1-9]|1[0-2])$/.test(s ?? '')

export function shiftMonth(month: string, by: number): string {
  const [y = 0, m = 1] = month.split('-').map(Number)
  const d = new Date(Date.UTC(y, m - 1 + by, 1))
  return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}`
}

export const monthName = (month: string): string => new Date(`${month}-01T00:00Z`).toLocaleDateString('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' })

/** The days on a calendar's page, whole weeks from Sunday. */
export function daysOf(month: string): string[] {
  const first = Date.parse(`${month}-01T00:00Z`)
  const start = first - new Date(first).getUTCDay() * DAY
  const end = Date.parse(`${shiftMonth(month, 1)}-01T00:00Z`)
  const weeks = Math.ceil((end - start) / (7 * DAY))
  return Array.from({ length: weeks * 7 }, (_, i) => new Date(start + i * DAY).toISOString().slice(0, 10))
}

export const nextDay = (day: string): string => new Date(Date.parse(`${day}T00:00Z`) + DAY).toISOString().slice(0, 10)

/** The moments a run of days begins and ends. */
export function spanOf(days: string[], zone: string): { from: string; to: string } {
  const [first = '', last = ''] = [days[0], days.at(-1)]
  return { from: fromZoned(`${first}T00:00`, zone) ?? '', to: fromZoned(`${nextDay(last)}T00:00`, zone) ?? '' }
}

export interface DayEntry {
  entry: CalendarEntry
  /** "22:00"; null on the days after its first. */
  at: string | null
}

/** What is on each day, in the zone the page shows. */
export function byDay(items: CalendarEntry[], days: string[], zone: string): Map<string, DayEntry[]> {
  const out = new Map<string, DayEntry[]>(days.map((d) => [d, []]))
  for (const entry of items) {
    const first = toZoned(entry.starts_at, zone).slice(0, 10)
    // One that ends at midnight is not on the next day.
    const last = toZoned(new Date(Math.max(Date.parse(entry.starts_at), Date.parse(entry.ends_at) - 1)).toISOString(), zone).slice(0, 10)
    for (const [day, list] of out) if (day >= first && day <= last) list.push({ entry, at: day === first ? formatTime(new Date(entry.starts_at), zone, 'clock') : null })
  }
  return out
}
