import { expect, test } from 'vitest'
import { clockText, fullIn } from './server'

test('when a disk is full', () => {
  const days = (full_in_days: number | null, pace_known = true) => fullIn({ full_in_days, pace_known })
  expect(days(null, false)).toBe('Known after two days')
  expect(days(null)).toBe('Not getting fuller')
  expect(days(0.04)).toBe('About 1 hour')
  expect(days(5.8)).toBe('About 6 days')
  expect(days(240)).toBe('About 8 months')
  expect(days(1e15)).toBe('Over a year')
})

test('how far the clock is off', () => {
  expect(clockText(-0.04)).toBe('On time')
  expect(clockText(1.2)).toBe('1 second ahead')
  expect(clockText(-45)).toBe('45 seconds behind')
  expect(clockText(600)).toBe('10 minutes ahead')
})
