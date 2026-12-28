import { expect, it } from 'vitest'
import { appliesTo, fromDraft, moved, ruleMatches, setMatches, settingsFrom, toDraft, type ConditionView, type Rule, type RuleSet } from './rules'

const conditions: ConditionView[] = [
  { kind: 'folder', folder_id: 2, folder: 'All hosts / HQ', subfolders: true },
  { kind: 'tag', group_id: 1, group: 'Role', choice_id: 4, choice: 'core' },
  { kind: 'folder', folder_id: 3, folder: 'Annex', subfolders: false },
  { kind: 'label', key: 'rack', value: null },
  { kind: 'label', key: 'app', value: 'web:8080' },
  { kind: 'host_group', host_group_id: 9, host_group: 'Payroll' },
]
const rule: Rule = {
  id: 1,
  rule_set: 'checking.intervals',
  position: 0,
  conditions,
  host_name: '^sw-',
  check_name: '^shop',
  check_types: ['http', 'tls'],
  port_roles: ['uplink'],
  settings: { 'check.interval_seconds': 300 },
  enabled: true,
  expires_at: null,
  expired: false,
  note: 'less noise',
  matches: 3,
}
const set: RuleSet = {
  key: 'checking.intervals',
  title: 'Intervals and attempts',
  topic: 'Checking',
  mode: 'merge',
  checks: true,
  settings: [
    { key: 'check.interval_seconds', default: 60 },
    { key: 'check.max_attempts', default: 3 },
    { key: 'new.thing', default: 1 },
  ],
  rules: 1,
}

it('puts alternatives of the same thing together', () => {
  expect(appliesTo(rule)).toEqual([
    { thing: 'Folder', any: ['HQ', 'Annex (not below it)'] },
    { thing: 'Role', any: ['core'] },
    { thing: 'Label', any: ['rack (any value)'] },
    { thing: 'Label', any: ['app:web:8080'] },
    { thing: 'Host group', any: ['Payroll'] },
    { thing: 'Host name', any: ['^sw-'] },
    { thing: 'Type of check', any: ['Website', 'Certificate'] },
    { thing: 'Port', any: ['Uplink'] },
    { thing: 'Check', any: ['^shop'] },
  ])
})

it('conditions survive the form', () => {
  expect(conditions.map((c, i) => fromDraft(toDraft(c, i)))).toEqual([
    { kind: 'folder', folder_id: 2, subfolders: true },
    { kind: 'tag', group_id: 1, choice_id: 4 },
    { kind: 'folder', folder_id: 3, subfolders: false },
    { kind: 'label', key: 'rack', value: null },
    { kind: 'label', key: 'app', value: 'web:8080' },
    { kind: 'host_group', host_group_id: 9 },
  ])
})

it('finds rules and sets by what they say', () => {
  expect(['annex', 'check every 5 min', 'NOISE', 'core hq'].map((q) => ruleMatches(rule, q))).toEqual([true, true, true, true])
  expect(ruleMatches(rule, 'data center')).toBe(false)
  expect([setMatches(set, 'tries'), setMatches(set, 'zone')]).toEqual([true, false])
})

it('leaves out empty settings and keeps unknown ones', () => {
  expect(settingsFrom(set, { 'check.interval_seconds': '120', 'check.max_attempts': ' ' }, { 'new.thing': 7, 'check.max_attempts': 5 })).toEqual({ 'check.interval_seconds': 120, 'new.thing': 7 })
  const link = { ...set, settings: [{ key: 'web.link', default: '' }] }
  expect(settingsFrom(link, { 'web.link': '' }, {})).toEqual({ 'web.link': '' })
})

it('moves a rule one place', () => {
  expect([moved([1, 2, 3], 3, -1), moved([1, 2, 3], 1, -1), moved([1, 2, 3], 1, 1)]).toEqual([
    [1, 3, 2],
    [1, 2, 3],
    [2, 1, 3],
  ])
})
