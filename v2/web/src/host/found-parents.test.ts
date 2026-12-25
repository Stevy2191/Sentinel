import { expect, test } from 'vitest'
import { reason, type FoundParent } from './found-parents'

const found = (part: Partial<FoundParent>): FoundParent => ({ id: 1, host: { id: 3, name: 'nas-01' }, parent: { id: 7, name: 'sw-01' }, source: 'links', basis: 'one_end', found_at: 0, ...part })

test('why a parent waits', () => {
  expect(reason(found({}))).toBe('Only one of the two reports the link')
  expect(reason(found({ basis: 'worked_out' }))).toBe('The switch has it in its MAC table')
  expect(reason(found({ basis: 'both_ends' }))).toBe('The way to it is not certain')
  expect(reason(found({ source: 'traceroute', basis: null }))).toBe('Traceroute goes through it')
})
