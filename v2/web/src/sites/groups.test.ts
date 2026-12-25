import { expect, test } from 'vitest'
import { groupDraft, groupInput, withMember, type Group } from './groups'

const group: Group = { id: 1, site_id: 2, name: 'Internet', state: 'ok', since: 0, members: [{ kind: 'circuit', id: 4, name: 'Fiber', used_for: 'primary', host_id: 3, state: 'up', in_use: true }], one_down: null, on_backup: 'warning', all_down: 'high', cuts_off: 9, service_id: 5 }

test('a group stays the same through the form', () => {
  expect(groupInput(groupDraft(group))).toEqual({ name: 'Internet', members: [{ kind: 'circuit', id: 4, used_for: 'primary' }], one_down: null, on_backup: 'warning', all_down: 'high', cuts_off: 9 })
})

test('something is in it once, and the second is a backup', () => {
  const one = withMember([], { kind: 'port', id: 1, name: 'a' })
  expect(one[0]?.used_for).toBe('primary')
  expect(withMember(one, { kind: 'port', id: 1, name: 'a' })).toBe(one)
  expect(withMember(one, { kind: 'host', id: 1, name: 'b' })[1]?.used_for).toBe('backup')
  expect(withMember(one, { kind: 'circuit', id: 2, name: 'c', used_for: 'primary' })[1]?.used_for).toBe('primary')
})
