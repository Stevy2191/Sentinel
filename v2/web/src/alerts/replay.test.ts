import { expect, it } from 'vitest'
import { afterText, peopleText } from './replay'

it('says when and whom', () => {
  expect([0, 59, 1800, 5400, 90_000].map(afterText)).toEqual(['At once', 'At once', 'After 30 min', 'After 1 h 30 min', 'After 1 d 1 h'])
  expect(peopleText([{ name: 'Alex Morgan', channels: ['Email', 'ntfy'] }, { name: 'IT space', channels: ['IT space'] }])).toBe('Alex Morgan (Email, ntfy), IT space')
  expect(peopleText(Array.from({ length: 8 }, (_, i) => ({ name: `P${i}`, channels: ['Email'] })))).toMatch(/P5 \(Email\) and 2 more$/)
})
