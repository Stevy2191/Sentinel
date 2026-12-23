import { describe, expect, it } from 'vitest'
import { actionText, changes, detailText, objectText, type AuditEntry } from './audit'

const entry = (e: Partial<AuditEntry>): AuditEntry => ({ seq: 1, at: '2026-12-01T10:00:00Z', actor_kind: 'user', actor: 'alex', action: 'host.update', outcome: 'success', detail: {}, diff: [], ...e })

describe('audit entries in words', () => {
  it('names actions', () => {
    expect(actionText({ action: 'host.update' })).toBe('Changed host')
    expect(actionText({ action: 'api_token.revoke' })).toBe('Revoked API token')
    expect(actionText({ action: 'auth.lockout' })).toBe('Locked out')
    // One nobody gave a name yet is still readable.
    expect(actionText({ action: 'new_part.did_it' })).toBe('new part did it')
  })
  it('names the object', () => {
    expect(objectText(entry({ target_type: 'host', target_id: '4', target_name: 'core-sw-01' }))).toBe('core-sw-01')
    expect(objectText(entry({ target_type: 'api_token', target_id: '7' }))).toBe('API token 7')
    expect(objectText(entry({}))).toBe('—')
  })
  it('opens up what was added, without empty and worked-out fields', () => {
    const added = entry({ action: 'host.create', diff: [{ path: '', before: null, after: { name: 'web-01', notes: '', site_id: 4 } }] })
    expect(changes(added)).toEqual([{ path: 'name', before: undefined, after: 'web-01' }])
    const labels = entry({ action: 'labels.host.set', detail: { host: 'web-01', before: [], after: ['rack:A1'] } })
    expect(detailText(labels)).toBe('labels: nothing → rack:A1')
  })
  it('sums up what changed', () => {
    const diff = [
      { path: 'address', before: '10.20.0.2', after: '10.20.0.3' },
      { path: 'enabled', before: true, after: false },
      { path: 'notes', before: null, after: 'x' },
    ]
    expect(detailText(entry({ diff, detail: { change_id: 3 } }))).toBe('address: 10.20.0.2 → 10.20.0.3 · enabled: yes → no · 1 more')
    expect(detailText(entry({ action: 'host.create', diff }))).toBe('')
    expect(detailText(entry({ action: 'auth.password', detail: { reason: 'unknown_user' } }))).toBe('reason: no such user')
  })
})
