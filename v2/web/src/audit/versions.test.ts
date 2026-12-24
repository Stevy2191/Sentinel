import { expect, test } from 'vitest'
import { fieldLines, summary, type ConfigChange } from './versions'

const change = (part: ConfigChange['part'], fields: ConfigChange['fields']): ConfigChange => ({ part, name: 'HQ', action: 'changed', fields })

test('changes are said in words', () => {
  expect(
    fieldLines(
      change('folder', [
        { path: 'inside', before: '', after: 'HQ/Rack A' },
        { path: 'settings.check.interval_seconds', before: null, after: 120 },
        { path: 'tags.Role', before: 'core', after: null },
        { path: 'site', before: null, after: { address: '1 Main St' } },
      ]),
    ),
  ).toEqual(['inside: All hosts → HQ / Rack A', 'Check every: not set → 2 min', 'tag Role: core → nothing', 'site: no → yes'])
  const conditions = [
    { kind: 'folder', folder: 'HQ', subfolders: false },
    { kind: 'tag', tag_group: 'Role', choices: ['core', 'edge'], not: true },
    { kind: 'severity', at_least: 'high' },
  ]
  expect(fieldLines(change('rule', [{ path: 'conditions', before: [], after: conditions }]))).toEqual(['applies to: everything → HQ (not below it), not Role: core, edge, high'])
  expect(fieldLines(change('alert_action', [{ path: 'steps', before: [], after: [{}] }]))).toEqual(['steps changed'])
})

test('a version says its first changes', () => {
  const v = { id: 1, at: 0, people: [], restored_from: null, first: false }
  expect(summary({ ...v, changes: Array.from({ length: 5 }, () => change('folder', [])) })).toBe('Folder HQ changed, Folder HQ changed, Folder HQ changed, and 2 more')
  expect(summary({ ...v, first: true, changes: [] })).toBe('The oldest version')
})
