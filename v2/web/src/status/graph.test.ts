import { describe, expect, it } from 'vitest'
import { formatValue, metricName, nearest, plot } from './graph'

describe('small graphs', () => {
  it('draws from zero and breaks the line where nothing was measured', () => {
    const p = plot([[0, 5], [10, 10], [20, 10], [90, 5], [100, 5]], 0, 100, 100, 10)
    expect(p?.line).toBe('M0 5L10 0L20 0M90 5L100 5')
    expect([p?.low, p?.high, p?.last]).toEqual([5, 10, 5])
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
    expect(formatValue(1536, 'B')).toBe('1.5 KB')
  })
})
