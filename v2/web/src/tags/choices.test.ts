import { expect, it } from 'vitest'
import type { TagGroup } from '../inventory/queries'
import { fromDrafts, groupMatches, movedRow, toDrafts } from './choices'

const group: TagGroup = {
  id: 2,
  built_in: 'criticality',
  name: 'Criticality',
  description: 'Alert severity',
  filled_by: 'You',
  hidden: false,
  read_only: false,
  hosts: 0,
  unset: 0,
  to_check: 0,
  choices: [
    { id: 1, name: 'high', built_in: 'high', is_default: false },
    { id: 2, name: 'mine', built_in: null, is_default: false },
  ],
}

it('keeps ids and order, and drops empty rows', () => {
  const drafts = [...toDrafts(group), { row: 2, id: null, name: ' new ', builtIn: false }, { row: 3, id: null, name: ' ', builtIn: false }]
  expect(fromDrafts(movedRow(drafts, 1, -1))).toEqual([
    { id: 2, name: 'mine' },
    { id: 1, name: 'high' },
    { id: null, name: 'new' },
  ])
  expect(movedRow(drafts, 0, -1)).toBe(drafts)
})

it('finds a group by name, purpose or choice', () => {
  expect(['crit', 'severity', 'MINE'].every((q) => groupMatches(group, q))).toBe(true)
  expect(groupMatches(group, 'role')).toBe(false)
})
