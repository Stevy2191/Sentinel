import { expect, it } from 'vitest'
import { bytes, checkRate, count, lag, fullness, rate, uptime, usedPct } from './health'

it('says sizes, times and rates in short', () => {
  expect(bytes(512)).toBe('512 bytes')
  expect(bytes(1536)).toBe('1.5 KB')
  expect(bytes(412 * 1024 ** 3)).toBe('412 GB')
  expect(bytes(-2 * 1024 ** 2)).toBe('-2 MB')
  expect(uptime(59)).toBe('0 min')
  expect(uptime(3 * 3600 + 120)).toBe('3 h 2 min')
  expect(uptime(95_000)).toBe('1 day 2 h')
  expect(uptime(23 * 86_400)).toBe('23 days')
  expect(lag(420)).toBe('0.4 s')
  expect(lag(12)).toBe('12 ms')
  expect(rate(1840.4)).toBe('1,840')
  expect(rate(0.46)).toBe('0.5')
  expect(checkRate(2 / 60)).toEqual({ name: 'Checks per minute', value: '2' })
  expect(checkRate(12.4)).toEqual({ name: 'Checks per second', value: '12' })
  expect(count(1, 'service')).toBe('1 service')
  expect(count(1200, 'host')).toBe('1,200 hosts')
})

it('says how full something is', () => {
  expect(usedPct({ total_bytes: 200, free_bytes: 50 })).toBe(75)
  expect(usedPct({ total_bytes: 0, free_bytes: 0 })).toBe(0)
  expect(fullness(80, 80, 90)).toBe('ok')
  expect(fullness(85, 80, 90)).toBe('warn')
  expect(fullness(95, 80, 90)).toBe('crit')
  expect(fullness(95, 90)).toBe('warn')
})
