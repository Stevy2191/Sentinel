import { describe, expect, it } from 'vitest'
import { daysText, periodText, type TimePeriod } from './time-periods'

const period = (part: Partial<TimePeriod>): TimePeriod => ({ id: 2, name: 'Business hours', description: '', built_in: null, time_zone: null, outside_of: null, hours: [], dates: [], now: false, ...part })

describe('time periods in words', () => {
  it('joins days that follow each other', () => {
    expect(daysText(['mon', 'tue', 'wed', 'thu', 'fri'])).toBe('Mon–Fri')
    expect(daysText(['sun', 'mon', 'tue', 'sat'])).toBe('Mon, Tue, Sat, Sun')
    expect(daysText(['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'])).toBe('Every day')
  })

  it('says when a period is', () => {
    const work = period({
      hours: [
        { days: ['mon', 'tue', 'wed'], from: '08:00', to: '17:00' },
        { days: ['sat'], from: '00:00', to: '24:00' },
      ],
      dates: [{ name: 'Christmas', first: '2026-12-25', last: null, every_year: true, from: null, to: null }],
    })
    expect(periodText(work, [])).toBe('Mon–Wed 08:00–17:00; Sat all day · 1 special day')
    expect(periodText(period({ id: 3, outside_of: 2 }), [work])).toBe('Every time outside Business hours')
    expect(periodText(period({}), [])).toBe('No hours')
  })
})
