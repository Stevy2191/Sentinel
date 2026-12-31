import { expect, it } from 'vitest'
import { isListed, parseSetting, SETTINGS, settingInput, settingText } from './settings'

const storage = 'levels.storage_pct'

it('says levels in words', () => {
  expect(settingText(storage, { high: { warning: 80, critical: 95 }, for_minutes: 5 })).toBe('warning at 80 %, critical at 95 %, after 5 min')
  expect(settingText('levels.fan_speed', { low: { critical: 500 }, for_minutes: 0 })).toBe('critical at 500 rpm or less')
  expect(settingText(storage, { for_minutes: 0 })).toBe('Never a problem')
  expect(settingText(storage, { full_in_days: { warning: 7 }, for_minutes: 0 })).toBe('warning when full in 7 days')
  expect(settingText('levels.port_used', { change: { drop_percent: 50, since: 'usual' }, for_minutes: 10 })).toBe('warning when 50 % under the usual, after 10 min')
  expect(settingText('levels.port_dropped', { high: { warning: 0.1, ok: 0.05 }, for_minutes: 0 })).toBe('warning at 0.1 % of packets')
  expect(settingText(storage, null)).toBe('As the device’s profile says')
})

it('levels survive the form', () => {
  const def = SETTINGS.find((s) => s.key === storage)!
  const levels = { high: { warning: 80 }, for_minutes: 5 }
  expect(parseSetting(def, settingInput(levels))).toEqual(levels)
  expect(parseSetting(def, settingInput({}))).toEqual({})
  expect(settingInput(null)).toBe('')
})

it('levels that nobody set are not listed', () => {
  expect(isListed({ key: storage, source: { kind: 'global' } })).toBe(false)
  expect(isListed({ key: storage, source: { kind: 'folder' } })).toBe(true)
  expect(isListed({ key: 'time_zone', source: { kind: 'global' } })).toBe(true)
})
