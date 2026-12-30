import { describe, expect, it } from 'vitest'
import { kindName, split, sum, weekDays } from './data'

describe('numbers of the Overview boxes', () => {
  it('adds up, and planned work is no trouble', () => {
    const s = split('hosts', { up: 10, ok: 2, down: 1, unreachable: 2, downtime: 1, paused: 1 }, '&folder_id=4')
    expect([s.good, s.all, sum(s.rest), sum(s.bad)]).toEqual([12, 17, 5, 3])
    expect(s.bad.map((p) => p.word)).toEqual(['down', 'unreachable'])
    expect(s.bad[0]?.to).toBe('/hosts?state=down&folder_id=4')
    expect(split('services', {})).toEqual({ good: 0, all: 0, rest: [], bad: [] })
  })

  it('names kinds in the plural', () => {
    expect(['Core switch', 'UPS', 'Server', 'Network device', 'Edge box', null].map((n) => kindName(n, 'hosts'))).toEqual(['Core switches', 'UPSes', 'Servers', 'Network devices', 'Edge box', 'Other'])
    expect(kindName('Ping', 'services')).toBe('Ping')
  })

  it('puts the hours of a week into days', () => {
    const start = Date.parse('2026-12-23T16:30:00Z')
    const steps = Array.from({ length: 168 }, (_, i) => ({ at: new Date(start + i * 3_600_000).toISOString(), critical: i, warning: 0, unknown: 0 }))
    const days = weekDays(steps, 'America/Chicago')
    expect(days).toHaveLength(7)
    expect(days.at(-1)?.day).toBe('Wed Dec 30')
    // 10:30 there now; the rest of today is not yet.
    expect(days.at(-1)?.hours[9]?.critical).toBe(167)
    expect(days.at(-1)?.hours[10]).toBeNull()
  })
})
