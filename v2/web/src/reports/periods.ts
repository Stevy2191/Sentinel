import type { Every, Period, Schedule } from './types'

export const PERIODS = [
  { value: 'day', label: 'Yesterday' },
  { value: 'week', label: 'Last week' },
  { value: 'month', label: 'Last month' },
  { value: 'quarter', label: 'Last quarter' },
  { value: 'year', label: 'Last year' },
  { value: 'days', label: 'The last days' },
  { value: 'dates', label: 'Dates I choose' },
]

/** Which choice of `PERIODS` it is. */
export const periodKey = (p: Period) => ('last' in p ? p.last : 'days' in p ? 'days' : 'dates')

export function periodOf(key: string, now: Period): Period {
  if (key === periodKey(now)) return now
  if (key === 'days') return { days: 30 }
  if (key === 'dates') return { from: '', to: '' }
  return { last: key as Every }
}

export const EVERY: Array<{ value: Schedule['every']; label: string }> = [
  { value: 'day', label: 'Every day' },
  { value: 'week', label: 'Every week' },
  { value: 'month', label: 'Every month' },
  { value: 'quarter', label: 'Every quarter' },
]

const ENDS: Record<number, string> = { 1: 'st', 2: 'nd', 3: 'rd', 21: 'st', 22: 'nd', 23: 'rd', 31: 'st' }
export const nth = (n: number) => `${n}${ENDS[n] ?? 'th'}`

const DAY: Record<string, string> = { mon: 'Monday', tue: 'Tuesday', wed: 'Wednesday', thu: 'Thursday', fri: 'Friday', sat: 'Saturday', sun: 'Sunday' }

/** "Every month on the 1st, 07:00" */
export function scheduleText(s: Schedule): string {
  if (!s.on) return ''
  const day = s.every === 'week' ? ` on ${DAY[s.weekday] ?? s.weekday}` : s.every === 'day' ? '' : ` on the ${nth(s.day)}`
  return `Every ${s.every}${day}, ${s.time}`
}
