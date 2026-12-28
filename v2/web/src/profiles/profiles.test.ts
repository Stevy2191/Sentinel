import { expect, test } from 'vitest'
import { checkName, copyOf, levelsText, matchText } from './profiles'

test('levels are read as people write them', () => {
  const of = (thresholds: Parameters<typeof levelsText>[0]['thresholds'], states = false) => levelsText({ thresholds, states, unit: '%' })
  expect(of({ high: { warning: 80, critical: 90 }, low: null, for_minutes: 5 })).toBe('80 % / 90 % for 5 min')
  expect(of({ low: { warning: 10, critical: 3 } })).toBe('below 10 % / 3 %')
  expect(of({ high: { critical: 95 } })).toBe('— / 95 %')
  expect(of(null, true)).toBe('The device says so')
  expect(of(null)).toBe('—')
})

test('a copy has an id and a name of its own, and keeps the rest', () => {
  const file = '# Ours\nformat: 1\nid: ups\nname: "UPS: any"\nchecks:\n  a:\n    name: Load\n'
  expect(copyOf(file, [])).toBe('# Ours\nformat: 1\nid: my-ups\nname: "UPS: any (own)"\nchecks:\n  a:\n    name: Load\n')
  expect(copyOf(file, ['my-ups', 'my-ups-2'])).toContain('id: my-ups-3\n')
})

test('names and matches', () => {
  expect(checkName({ name: 'Memory {label}' })).toBe('Memory')
  expect(checkName({ name: '{label}' })).toBe('Each by its name')
  expect(matchText({ object_id: '1.3.6', description: 'IOS-XE', answers: null })).toBe('sysObjectID 1.3.6 and sysDescr “IOS-XE”')
})
