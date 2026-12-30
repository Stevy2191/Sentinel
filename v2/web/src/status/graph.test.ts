import { describe, expect, it } from 'vitest'
import { breaks, formatValue, metricName, nearest, plot } from './graph'

describe('small graphs', () => {
  it('draws from zero and breaks the line where nothing was measured', () => {
    const p = plot([[0, 5], [10, 10], [20, 10], [90, 5], [100, 5]], 0, 100, 100, 10)
    expect(p?.line).toBe('M0 5L10 0L20 0M90 5L100 5')
    expect([p?.low, p?.high, p?.last]).toEqual([5, 10, 5])
  })
  it('draws on when something is read more often from some moment on', () => {
    const at = [...Array.from({ length: 12 }, (_, i) => i * 300), ...Array.from({ length: 30 }, (_, i) => 3600 + i * 60)]
    const starts = (t: number[]) => breaks(t).flatMap((b, i) => (b ? [t[i]] : []))
    expect(starts(at)).toEqual([0])
    expect(starts(at.map((t) => 5400 - t).reverse())).toEqual([5400 - at[at.length - 1]!])
    // What is missing still shows, in either part.
    expect(starts(at.filter((t) => t < 900 || t > 2100))).toEqual([0, 2400])
    expect(starts(at.filter((t) => t < 4200 || t > 4500))).toEqual([0, 4560])
  })
  it('manages one point, all zeros, and nothing', () => {
    expect(plot([[50, 3]], 0, 100, 100, 10)?.line).toBe('M50 0')
    expect(plot([[0, 0], [100, 0]], 0, 100, 100, 10)?.line).toBe('M0 10L100 10')
    expect(plot([], 0, 100, 100, 10)).toBeNull()
  })
  it('finds the point under the mouse', () => {
    expect(nearest([[0, 0], [10, 0], [40, 0]], 24)).toBe(1)
    expect(nearest([[0, 0], [10, 0], [40, 0]], 26)).toBe(2)
  })
  it('names and formats measurements', () => {
    expect(metricName({ metric: 'response_time', instance: '' })).toBe('Response time')
    expect(metricName({ metric: 'loss', instance: 'eth0' })).toBe('Packet loss (eth0)')
    expect(metricName({ metric: 'port.in', instance: '97' })).toBe('In')
    expect(formatValue(12.345, 'ms')).toBe('12.3 ms')
    expect(formatValue(1234.5, '%')).toBe('1,235%')
    expect(formatValue(-0.04, 's')).toBe('0 s')
    expect(formatValue(1536, 'B')).toBe('1.5 KB')
    expect(formatValue(1536, 'B/s')).toBe('1.5 KB/s')
    expect(formatValue(95_000, 's')).toBe('1 day 2 h')
    expect(formatValue(-0.4, 's')).toBe('-0.4 s')
  })
})
