import { expect, it } from 'vitest'
import { dropping, failing, lookOf, percent, type QosClass, type SlaOperation } from './ip-sla'

const watched = { service_id: 1, service_state: 'enabled' as const }

it('shows how an operation went', () => {
  const all = ['OK', 'Over its threshold', 'No answer in time', 'Something new', 'Not running', 'No result yet']
  expect(all.map((says) => lookOf({ says }))).toEqual(['ok', 'warn', 'bad', 'bad', 'none', 'none'])
})

it('counts only what somebody watches', () => {
  const op = (says: string, more = {}) => ({ says, ...watched, ...more }) as SlaOperation
  expect(failing([op('OK'), op('No answer in time'), op('Not running'), op('Failed', { service_state: 'disabled' })])).toBe(1)
  const drops = (status: string | null, more = {}) => ({ status, ...watched, ...more }) as QosClass
  expect(dropping([drops('OK'), drops('WARNING'), drops(null), drops('CRITICAL', { service_id: null })])).toBe(1)
})

it('does not call a little nothing', () => {
  expect([0, 0.04, 0.4, 7.4, 100].map(percent)).toEqual(['0%', '<0.1%', '0.4%', '7.4%', '100%'])
})
