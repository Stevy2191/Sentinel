import { expect, it } from 'vitest'
import { onDuty, turnText, type Duty, type Rotation } from './on-call'

const duty = (user_id: number, starts_at: string, ends_at: string): Duty => ({ user_id, name: `P${user_id}`, absent: false, starts_at, ends_at, cover_id: null })

it('knows who is on duty', () => {
  const plan = [duty(1, '2026-12-28T14:00:00Z', '2027-01-04T14:00:00Z'), duty(2, '2027-01-04T14:00:00Z', '2027-01-11T14:00:00Z')]
  const r = { plan } as Rotation
  expect(onDuty(r, Date.parse('2026-12-24T00:00:00Z'))).toBeNull()
  expect(onDuty(r, Date.parse('2026-12-28T14:00:00Z'))?.user_id).toBe(1)
  expect(onDuty(r, Date.parse('2027-01-04T14:00:00Z'))?.user_id).toBe(2)
})

it.each([
  [1, 'Every day'],
  [3, 'Every 3 days'],
  [7, 'Every week'],
  [14, 'Every 2 weeks'],
])('%i days', (days, text) => expect(turnText(days)).toBe(text))
