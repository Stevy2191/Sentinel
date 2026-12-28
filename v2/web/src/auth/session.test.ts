import { describe, expect, it } from 'vitest'
import type { Me } from '../api/types'
import { safeNext, startPage } from './session'

describe('safeNext', () => {
  it.each([
    ['/hosts?state=down#x', '/hosts?state=down#x'],
    [null, '/'],
    ['', '/'],
    ['hosts', '/'],
    ['//evil.example', '/'],
    ['/\\evil.example', '/'],
    ['/.//evil.example', '/'],
    ['/\t/evil.example', '/'],
    ['https://evil.example/', '/'],
    ['/login?next=/login', '/'],
  ])('%s goes to %s', (next, want) => expect(safeNext(next)).toBe(want))
})

describe('startPage', () => {
  const me = (own: string | null, role: string | null, permissions: string[] = []) => ({ access: { admin: false, permissions, start_page: role }, preferences: { start_page: own } }) as unknown as Me
  it.each([
    ['nothing picked', me(null, null), '/'],
    ['the role’s', me(null, '/problems'), '/problems'],
    ['their own first', me('/hosts', '/problems'), '/hosts'],
    ['their own Overview', me('/', '/problems'), '/'],
    ['a page they may not open', me(null, '/admin/audit'), '/'],
    ['a page they may open', me(null, '/admin/audit', ['audit.view']), '/admin/audit'],
    ['their own is gone', me('/admin/audit', '/problems'), '/problems'],
    ['no such page', me(null, '/nowhere'), '/'],
  ])('%s', (_, who, want) => expect(startPage(who)).toBe(want))
})
