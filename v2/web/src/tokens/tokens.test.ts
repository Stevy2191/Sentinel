import { expect, it } from 'vitest'
import { expiry } from './tokens'

const NOW = Date.UTC(2026, 11, 1)
const at = (days: number) => ({ active: days > 0, expires_at: new Date(NOW + days * 86_400_000).toISOString() })

it('says when a token stops working only when it is close', () => {
  expect(expiry(at(90), NOW)).toEqual({ kind: 'ok', text: '' })
  expect(expiry(at(12), NOW)).toEqual({ kind: 'soon', text: 'In 12 days' })
  expect(expiry(at(1), NOW)).toEqual({ kind: 'soon', text: 'In 1 day' })
  expect(expiry(at(0.5), NOW)).toEqual({ kind: 'soon', text: 'Within a day' })
  expect(expiry(at(-3), NOW)).toEqual({ kind: 'expired', text: 'Expired' })
})
