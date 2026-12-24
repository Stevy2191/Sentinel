import { expect, test } from 'vitest'
import type { AuditEntry } from '../audit/audit'
import { becomesText, willText } from './pending'

test('a change that waits is said as something to come', () => {
  const say = (action: string) => willText({ action } as AuditEntry)
  expect(say('rule.create')).toBe('Add rule')
  expect(say('host_bulk_edit.update')).toBe('Change host')
  expect(say('folder.delete')).toBe('Delete folder')
  expect(say('tags.reset')).toBe('Reset the built-in tags')
  expect(becomesText({ key: 'check.interval_seconds', before: 120, after: 300 })).toBe('Check every: 2 min → 5 min')
})
