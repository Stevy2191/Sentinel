import { expect, it } from 'vitest'
import { fromZoned, toZoned } from './zoned'

it.each([
  ['2027-01-31T17:00', 'America/Chicago', '2027-01-31T23:00:00.000Z'],
  ['2027-07-01T00:00', 'America/Chicago', '2027-07-01T05:00:00.000Z'],
  ['2027-03-14T03:30', 'America/Chicago', '2027-03-14T08:30:00.000Z'],
  ['2027-11-06T23:30', 'America/Chicago', '2027-11-07T04:30:00.000Z'],
  ['2027-01-31T17:00', 'UTC', '2027-01-31T17:00:00.000Z'],
])('%s in %s', (text, zone, iso) => {
  expect(fromZoned(text, zone)).toBe(iso)
  expect(toZoned(iso, zone)).toBe(text)
})

it('refuses what is no time', () => {
  expect(fromZoned('', 'UTC')).toBeNull()
  expect(toZoned('x', 'UTC')).toBe('')
})
