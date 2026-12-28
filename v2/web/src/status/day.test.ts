import { describe, expect, it } from 'vitest'
import { barsOf, dayText, linesOf } from './day'
import type { HostDay } from './types'

// 2026-12-26 15:42 UTC.
const to = Date.UTC(2026, 11, 26, 15, 42) / 1000
const at = (h: number, m: number) => Date.UTC(2026, 11, 26, h, m) / 1000
const day = (...stretches: HostDay['stretches']): HostDay => ({ from: to - 86_400, to, up_pct: 100, stretches })

describe('bars of a day', () => {
  it('begin on the half hour and cover exactly 24 hours', () => {
    const bars = barsOf(day())
    expect(bars).toHaveLength(49)
    expect(bars[0]!.to - bars[0]!.from).toBe(18 * 60)
    expect(bars[1]!.from % 1800).toBe(0)
    expect(bars.at(-1)!.to).toBe(to)
    expect(new Set(bars.map((b) => b.state))).toEqual(new Set(['up']))
    const even = { ...day(), from: at(15, 30) - 86_400, to: at(15, 30) }
    expect(barsOf(even)).toHaveLength(48)
  })

  it('show the worst that happened, however short', () => {
    const d = day({ state: 'down', from: at(10, 2), to: at(10, 7) }, { state: 'planned', from: at(10, 7), to: at(11, 0) })
    const bars = barsOf(d).filter((b) => b.state !== 'up')
    expect(bars.map((b) => b.state)).toEqual(['down', 'planned'])
    expect(linesOf(bars[0]!, d, 'UTC')).toEqual(['Down 10:02 to 10:07 (5 min)', 'Planned downtime 10:07 to 11:00 (53 min)'])
    expect(dayText(d)).toBe('Last 24 hours: down for 5 min, planned downtime for 53 min')
  })

  it('say what goes on, and what began before', () => {
    const d = day({ state: 'down', from: to - 86_400, to: at(1, 0) }, { state: 'down', from: at(15, 0), to })
    const bars = barsOf(d)
    expect(linesOf(bars[0]!, d, 'UTC')).toEqual(['Down until 01:00'])
    expect(linesOf(bars.at(-1)!, d, 'UTC')).toEqual(['Down since 15:00 (42 min)'])
    expect(linesOf(bars[30]!, d, 'UTC')).toEqual(['Up'])
    const all = day({ state: 'down', from: to - 86_400, to })
    expect(linesOf(barsOf(all)[3]!, all, 'UTC')).toEqual(['Down all day'])
  })

  it('leave out the time before the host was added', () => {
    const d = day({ state: 'unwatched', from: to - 86_400, to: at(12, 10) })
    const bars = barsOf(d)
    // From 12:00 on it was there for part of the time.
    expect(bars.filter((b) => b.state === 'unwatched').at(-1)!.to).toBe(at(12, 0))
    expect(linesOf(bars[0]!, d, 'UTC')).toEqual(['Not added yet'])
    expect(linesOf(bars.find((b) => b.from === at(12, 0))!, d, 'UTC')).toEqual(['Up'])
    expect(dayText(d)).toBe('Last 24 hours: never down')
  })
})
