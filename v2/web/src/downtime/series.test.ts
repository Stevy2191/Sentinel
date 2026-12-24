import { describe, expect, it } from 'vitest'
import { byDay, daysOf, isMonth, repeatText, shiftMonth, spanOf, split, type CalendarEntry } from './series'

const CT = 'America/Chicago'
const entry = (starts_at: string, ends_at: string): CalendarEntry => ({ id: 1, series_id: null, series_day: null, state: 'upcoming', starts_at, ends_at, reason: 'x', by: 'alex', targets: [] })

describe('recurring downtime', () => {
  it('reads as words', () => {
    expect(repeatText({ repeats: 'daily', days: [], week: null })).toBe('Daily')
    expect(repeatText({ repeats: 'weekly', days: ['mon', 'tue', 'wed', 'sat'], week: null })).toBe('Weekly, Mon–Wed, Sat')
    expect(repeatText({ repeats: 'monthly', days: ['tue'], week: 2 })).toBe('Monthly, 2nd Tue')
    expect(repeatText({ repeats: 'monthly', days: ['sun'], week: -1 })).toBe('Monthly, last Sun')
  })
  it('comes before the rest of a paged list', () => {
    expect(split(1, 50, 3)).toEqual({ mine: [0, 3], offset: 0, limit: 47 })
    expect(split(2, 50, 3)).toEqual({ mine: [3, 3], offset: 47, limit: 50 })
    expect(split(1, 50, 60)).toEqual({ mine: [0, 50], offset: 0, limit: 0 })
    expect(split(2, 50, 60)).toEqual({ mine: [50, 60], offset: 0, limit: 40 })
  })
})

describe('the calendar', () => {
  it('shows whole weeks', () => {
    const days = daysOf('2026-12')
    expect([days[0], days.at(-1), days.length]).toEqual(['2026-11-29', '2027-01-02', 35])
    expect(shiftMonth('2026-12', 1)).toBe('2027-01')
    expect([isMonth('2026-12'), isMonth('2026-13'), isMonth(null)]).toEqual([true, false, false])
    // Daylight saving begins on March 8.
    expect(spanOf(daysOf('2026-03'), CT)).toEqual({ from: '2026-03-01T06:00:00.000Z', to: '2026-04-05T05:00:00.000Z' })
  })
  it('puts a downtime on each of its days', () => {
    const days = daysOf('2026-12')
    const on = (e: CalendarEntry) => [...byDay([e], days, CT)].filter(([, l]) => l.length > 0).map(([d, l]) => [d, l[0]?.at])
    expect(on(entry('2026-12-09T04:00:00Z', '2026-12-09T08:00:00Z'))).toEqual([['2026-12-08', '22:00'], ['2026-12-09', null]])
    expect(on(entry('2026-12-09T04:00:00Z', '2026-12-09T06:00:00Z'))).toEqual([['2026-12-08', '22:00']])
  })
})
