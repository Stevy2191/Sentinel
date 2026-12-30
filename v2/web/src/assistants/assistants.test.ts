import { expect, test } from 'vitest'
import { activityText, fieldLines, valueText } from './assistants'

test('only what changes inside an object is a line', () => {
  expect(fieldLines([{ field: 'params', before: { port: 80, tls: false }, after: { port: 443, tls: false } }])).toEqual([{ field: 'port', before: 80, after: 443 }])
  // One that goes away.
  expect(fieldLines([{ field: 'when_open', before: { a_b: 1 }, after: { c: 2 } }])).toEqual([
    { field: 'when open › a b', before: 1, after: null },
    { field: 'when open › c', before: null, after: 2 },
  ])
  // Something new has no "before".
  expect(fieldLines([{ field: 'params', after: { port: 443 } }])).toEqual([{ field: 'port', before: undefined, after: 443 }])
  expect(fieldLines([{ field: 'labels', before: [], after: ['a'] }])).toEqual([{ field: 'labels', before: [], after: ['a'] }])
})

test('values read as words', () => {
  expect(valueText('')).toBe('nothing')
  expect(valueText(null)).toBe('nothing')
  expect(valueText(true)).toBe('yes')
  expect(valueText(['a', 2])).toBe('a, 2')
  expect(valueText('{step1.id}')).toBe('what step 1 makes')
  expect(valueText([{ a: 1 }])).toBe('[{"a":1}]')
})

test('what an assistant did, and how it went', () => {
  expect(activityText({ action: 'assistant.read', outcome: 'success', by: 'Claude' })).toBe('Looked')
  expect(activityText({ action: 'assistant.approve', outcome: 'failure', by: 'alex' })).toBe('alex said yes, failed')
  expect(activityText({ action: 'assistant.refused', outcome: 'denied', by: 'Claude' })).toBe('Refused')
})
