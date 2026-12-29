import { expect, it } from 'vitest'
import { behind, outage, toggle } from './town'

it('sends one message for a switch and holds back what is behind it', () => {
  expect(outage(new Set(['annex-dist-01']))).toEqual({ down: ['annex-dist-01'], unreachable: ['annex-ap-01', 'annex-fs-01'] })
  expect(behind('core-sw-01')).toHaveLength(7)
  // One that was down already is behind it now.
  expect(outage(new Set(['app-01', 'core-sw-01'])).down).toEqual(['core-sw-01'])
})

it('brings back what keeps a dark building dark', () => {
  const cut = toggle(new Set(), 'annex-dist-01')
  expect([...cut]).toEqual(['annex-dist-01'])
  expect(toggle(cut, 'annex-fs-01').size).toBe(0)
  expect(toggle(cut, 'annex-dist-01').size).toBe(0)
})
