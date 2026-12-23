import { expect, it } from 'vitest'
import { bytes, lag, rate, uptime } from './health'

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
})
