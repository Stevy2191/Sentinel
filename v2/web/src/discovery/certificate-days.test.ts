import { expect, test } from 'vitest'
import { daysLeft, daysText } from './certificate-days'

test('how long a certificate still holds', () => {
  const now = 1_800_000_000
  const says = (seconds: number) => daysText(daysLeft(now + seconds, now))
  expect(says(3_600)).toBe('In less than a day')
  expect(says(86_400)).toBe('In 1 day')
  expect(says(400 * 86_400)).toBe('In 400 days')
  expect(says(-60)).toBe('Ended today')
  expect(says(-86_460)).toBe('Ended yesterday')
  expect(says(-3 * 86_400 - 60)).toBe('Ended 3 days ago')
})
