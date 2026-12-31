import { describe, expect, it, test } from 'vitest'
import { byPath } from './queries'
import { parseLabels } from './labels'
import { SETTINGS, duration, parseSetting, settingName, settingText } from './settings'

describe('settings', () => {
  it('writes durations people read at a glance', () => {
    expect([45, 60, 90, 120, 300, 3600, 5400, 86400].map(duration)).toEqual(['45 s', '60 s', '90 s', '2 min', '5 min', '1 h', '90 min', '1 d'])
  })
  it('names and shows values, also of settings it does not know', () => {
    expect(settingName('check.interval_seconds')).toBe('Check every')
    expect(settingName('new.setting')).toBe('new.setting')
    expect(settingText('check.max_attempts', 3)).toBe('3')
    expect(settingText('web.link', '')).toBe('None')
    expect(settingText('snmp.credentials', [])).toBe('None')
    const names = new Map([[3, 'network-ro']])
    expect(settingText('snmp.credentials', [3], names)).toBe('network-ro')
    expect(settingText('snmp.credentials', [3, 5], names)).toBe('network-ro, credential 5')
    expect(settingText('snmp.credentials', ['network-ro'])).toBe('network-ro')
  })
  it('sends numbers as numbers, and nonsense as typed for the server to refuse', () => {
    const interval = SETTINGS[0]!
    expect(parseSetting(interval, '120')).toBe(120)
    expect(parseSetting(interval, 'often')).toBe('often')
    expect(parseSetting(interval, ' ')).toBe(' ')
  })
})

describe('labels', () => {
  it('reads a list', () => {
    expect(parseLabels('rack:A1, url:https://x.example.org ,').labels).toEqual([
      { key: 'rack', value: 'A1' },
      { key: 'url', value: 'https://x.example.org' },
    ])
  })
  it('says what is wrong', () => {
    expect(parseLabels('rack').error).toContain('“rack”')
    expect(parseLabels('rack:').error).toBeDefined()
  })
})

test('folders are in the order of the tree, with numbers as numbers', () => {
  const at = (...path: string[]) => ({ path })
  const all = [at('Site 10'), at('HQ', 'Floor 2'), at('annex'), at('Site 9'), at(), at('HQ Annex'), at('HQ')]
  expect(all.sort(byPath).map((f) => f.path.join(' / '))).toEqual(['', 'annex', 'HQ', 'HQ / Floor 2', 'HQ Annex', 'Site 9', 'Site 10'])
})
