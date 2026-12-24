import { describe, expect, it } from 'vitest'
import { actionText, objectText, type AuditEntry } from './audit'
import { changes, detailText } from './details'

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
    expect(objectText(entry({ action: 'problem.close', target_type: 'problem', target_id: '7', detail: { problems: [7], about: 'nas-01 / Disk full' } }))).toBe('nas-01 / Disk full')
    expect(objectText(entry({ action: 'problem.acknowledge', detail: { problems: [7, 8] } }))).toBe('2 problems')
    expect(objectText(entry({ action: 'downtime.create', target_type: 'downtime', target_id: '3', detail: { about: ['core-sw-01', 'Annex'] } }))).toBe('core-sw-01, Annex')
    expect(objectText(entry({ action: 'downtime_series.skip', target_type: 'downtime_series', target_id: '3', detail: { about: ['core-sw-01', 'Annex'] } }))).toBe('core-sw-01, Annex')
    expect(objectText(entry({}))).toBe('—')
  })
  it('opens up what was added, without empty and worked-out fields', () => {
    const added = entry({ action: 'host.create', diff: [{ path: '', before: null, after: { name: 'web-01', notes: '', site_id: 4 } }] })
    expect(changes(added)).toEqual([{ name: 'name', before: 'nothing', after: 'web-01' }])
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
    expect(detailText(entry({ action: 'auth.password', detail: { reason: 'unknown_user' } }))).toBe('No such user')
  })
  it('says how a sign-in went', () => {
    const password = entry({ action: 'auth.password', detail: { reason: 'password' } })
    expect([actionText(password), detailText(password)]).toEqual(['Password accepted', 'Second step next'])
    const wrong = entry({ action: 'auth.password', outcome: 'failure', detail: { reason: 'wrong_password' } })
    expect([actionText(wrong), detailText(wrong)]).toEqual(['Password', 'Wrong password'])
    expect(detailText(entry({ action: 'auth.passkey_sign_in', detail: { method: 'passkey', reason: 'ok' } }))).toBe('')
    const microsoft = entry({ action: 'auth.microsoft', outcome: 'denied', detail: { reason: 'no_group', second_step: true } })
    expect([actionText(microsoft), detailText(microsoft)]).toEqual(['Sign-in with Microsoft', 'In no group that gives access'])
    expect(detailText(entry({ action: 'auth.lockout', detail: { failures: 5, seconds: 900 } }))).toBe('For 15 min, after 5 wrong passwords')
    expect(detailText(entry({ action: 'auth.address_blocked', detail: { failures: 30, minutes: 10 } }))).toBe('30 failed sign-ins in 10 min')
    expect(detailText(entry({ action: 'user.password_set', detail: { by_self: true, must_change: false } }))).toBe('Their own password')
    expect(detailText(entry({ action: 'auth.passkey_added', detail: { name: 'Laptop', passkey_id: 2 } }))).toBe('')
  })
  it('names folders instead of their ids', () => {
    const moved = [
      { path: 'folder_id', before: 1, after: 6 },
      { path: 'folder_path', before: [], after: ['HQ', 'Services'] },
    ]
    expect(detailText(entry({ diff: moved }))).toBe('folder: All hosts → HQ / Services')
    const folder = [
      { path: 'parent_id', before: 1, after: 2 },
      { path: 'path', before: ['Lab'], after: ['HQ', 'Lab'] },
    ]
    expect(detailText(entry({ action: 'folder.update', target_type: 'folder', diff: folder }))).toBe('inside: All hosts → HQ')
    const renamed = [
      { path: 'name', before: 'Lab', after: 'Test' },
      { path: 'path', before: ['Lab'], after: ['Test'] },
    ]
    expect(detailText(entry({ action: 'folder.update', target_type: 'folder', diff: renamed }))).toBe('name: Lab → Test')
  })
  it('gives the value of a setting and where it is', () => {
    const at = { target_type: 'folder_setting', target_id: '6:check.max_attempts', target_name: 'check.max_attempts on Servers' }
    const value = { folder_id: 6, key: 'check.max_attempts', value: 2 }
    const added = entry({ ...at, action: 'folder_setting.create', diff: [{ path: '', before: null, after: value }] })
    expect([objectText(added), detailText(added)]).toEqual(['Tries before it is a problem on Servers', '2'])
    expect(changes(added)).toEqual([{ name: 'value', before: 'nothing', after: '2' }])
    expect(detailText(entry({ ...at, action: 'folder_setting.delete', diff: [{ path: '', before: value, after: null }] }))).toBe('Was 2')
    const every = entry({ action: 'host_setting.update', target_type: 'host_setting', target_id: '4:check.interval_seconds', target_name: 'check.interval_seconds on core-sw-01', diff: [{ path: 'value', before: 60, after: 300 }] })
    expect([objectText(every), detailText(every)]).toEqual(['Check every on core-sw-01', '60 s → 5 min'])
    const mail = entry({ action: 'setting.update', target_type: 'setting', target_id: 'smtp.password', diff: [{ path: 'value.sealed', before: '[redacted]', after: '[redacted]' }] })
    expect([objectText(mail), detailText(mail)]).toEqual(['Mail password', 'Changed'])
  })
  it('leaves out bookkeeping and hides secrets', () => {
    const off = [
      { path: 'disabled', before: false, after: true },
      { path: 'token_version', before: '[redacted]', after: '[redacted]' },
    ]
    expect(detailText(entry({ action: 'user.update', target_type: 'user', diff: off }))).toBe('Turned off')
    expect(detailText(entry({ action: 'service.update', diff: [{ path: 'params.community', before: '[redacted]', after: '[redacted]' }] }))).toBe('community changed')
  })
  it('names roles, tags and places', () => {
    const access = entry({ action: 'user_access.create', target_type: 'user_access', diff: [{ path: '', before: null, after: { role_ids: [3], scope: [6] } }], names: { 'role:3': 'Viewer', 'folder:6': 'HQ' } })
    expect(detailText(access)).toBe('Viewer · HQ')
    expect(detailText({ ...access, diff: [{ path: '', before: null, after: { role_ids: [9], scope: [] } }] })).toBe('role 9 · Everywhere')
    expect(detailText(entry({ action: 'tags.folder.set', detail: { group: 'Role', choice: 'server' } }))).toBe('Role: server')
    expect(detailText(entry({ action: 'tags.host.set', detail: { group_id: 1, choice: null }, names: { 'tag_group:1': 'Role' } }))).toBe('Role: cleared')
    const conditions = [{ kind: 'folder', folder_id: 6, subfolders: true }, { kind: 'tag', group_id: 1, choice_id: 1007 }]
    const rule = entry({ action: 'rule.create', target_type: 'rule', target_id: '5', target_name: 'checking.intervals', diff: [{ path: '', before: null, after: { rule_set: 'checking.intervals', conditions, settings: { 'check.max_attempts': 5 } } }], names: { 'folder:6': 'HQ', 'tag_group:1': 'Role', 'tag_choice:1:1007': 'server' } })
    expect([objectText(rule), detailText(rule)]).toEqual(['Intervals and attempts', 'Tries before it is a problem: 5 · On HQ, Role: server'])
  })
})
