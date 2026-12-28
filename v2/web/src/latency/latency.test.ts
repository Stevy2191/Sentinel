import { expect, it } from 'vitest'
import { isAddress, lossText, shape, summary, topOf, type LatencyPoint } from './latency'

const p = (at: number, best: number | null, typical = best, worst = best, lost = 0): LatencyPoint => ({ at, best, typical, worst, jitter: best === null ? null : 1, lost })

it('sums up a piece of time', () => {
  const points = [p(0, 4, 5, 9), p(60, 3, 4, 30), p(120, null, null, null, 100), p(180, 4, 6, 7)]
  expect(summary(points)).toEqual({ best: 3, typical: 5, worst: 30, jitter: 1, lost: 25 })
  expect(summary([])).toEqual({ best: null, typical: null, worst: null, jitter: null, lost: null })
})

it('leaves a hole where nothing came back or nothing was measured', () => {
  const same = (v: number) => v
  const s = shape([p(0, 1, 2, 3), p(60, 1, 2, 3), p(120, null), p(180, 1, 2, 3), p(240, 1, 2, 3), p(900, 1, 2, 3), p(960, 1, 2, 3)], 60, same, same)
  expect(s.line).toBe('M0 2L60 2M180 2L240 2M900 2L960 2')
  expect(s.band.match(/Z/g)).toHaveLength(3)
  expect(s.band.startsWith('M0 3L60 3L60 1L0 1Z')).toBe(true)
  expect(shape([p(5, 1, 2, 3)], 60, same, same).line).toBe('M5 2L6 2')
})

it('does not let one slow answer flatten the rest', () => {
  const calm = Array.from({ length: 199 }, (_, i) => p(i * 60, 4, 5, 8))
  expect(topOf([...calm, p(12_000, 4, 5, 900)])).toBe(8)
  expect(topOf([p(0, null)])).toBe(1)
})

it('writes loss', () => {
  expect([null, 0, 0.04, 0.9, 12.4, 100].map(lossText)).toEqual(['—', '0%', '<0.1%', '0.9%', '12%', '100%'])
})

it('knows an address from a search', () => {
  for (const a of ['1.1.1.1', '2001:db8::1', 'gw.example.org']) expect(isAddress(a)).toBe(true)
  for (const a of ['', 'core-sw', '1.1.1', 'fw hq']) expect(isAddress(a)).toBe(false)
})
