import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const
export type Day = (typeof DAYS)[number]
export const DAY_NAMES: Record<Day, string> = { mon: 'Mon', tue: 'Tue', wed: 'Wed', thu: 'Thu', fri: 'Fri', sat: 'Sat', sun: 'Sun' }

export interface Hours {
  days: Day[]
  /** "08:00". */
  from: string
  /** "24:00" is midnight; not after `from`: until then the next day. */
  to: string
}

/** Days that differ from the week, such as holidays. */
export interface Special {
  name: string
  /** "2026-12-25". */
  first: string
  last: string | null
  every_year: boolean
  /** The only hours that count then; none do when null. */
  from: string | null
  to: string | null
}

export interface TimePeriod {
  id: number
  name: string
  description: string
  built_in: 'always' | 'business_hours' | 'after_hours' | null
  /** Null: that of the top folder. */
  time_zone: string | null
  /** Every time outside this other period. */
  outside_of: number | null
  hours: Hours[]
  dates: Special[]
  /** It is now in this period. */
  now: boolean
}

export const useTimePeriods = () => useQuery({ queryKey: ['time-periods'], queryFn: ({ signal }) => api<TimePeriod[]>('GET', '/time-periods', undefined, signal), refetchInterval: 60_000 })

/** "Mon–Fri, Sun". */
export function daysText(days: Day[]): string {
  if (days.length === DAYS.length) return 'Every day'
  const runs: Day[][] = []
  let open = false
  for (const d of DAYS) {
    if (days.includes(d)) {
      if (open) runs.at(-1)?.push(d)
      else runs.push([d])
    }
    open = days.includes(d)
  }
  return runs
    .map((run) => run.map((d) => DAY_NAMES[d]))
    .map((names) => (names.length > 2 ? `${names[0]}–${names.at(-1)}` : names.join(', ')))
    .join(', ')
}

const timesText = (from: string, to: string) => (from === '00:00' && (to === '24:00' || to === '00:00') ? 'all day' : `${from}–${to}`)

/** What a period is, in a line or two. */
export function periodText(p: TimePeriod, all: TimePeriod[]): string {
  if (p.built_in === 'always') return 'Every hour of every day'
  if (p.outside_of !== null) return `Every time outside ${all.find((x) => x.id === p.outside_of)?.name ?? 'another period'}`
  const week = p.hours.map((h) => `${daysText(h.days)} ${timesText(h.from, h.to)}`).join('; ')
  const days = p.dates.length > 0 ? `${p.dates.length} special ${p.dates.length === 1 ? 'day' : 'days'}` : ''
  return [week || 'No hours', days].filter(Boolean).join(' · ')
}
