import { describe, expect, it } from 'vitest'
import type { Folder } from '../inventory/queries'
import { accessBody, accessProblem, foldersInside, grantLines, personMatches, type Person, type Role } from './access'

const folder = (id: number, parent_id: number | null, name: string) => ({ id, parent_id, name }) as Folder
const FOLDERS = [folder(1, null, 'All hosts'), folder(2, 1, 'HQ'), folder(3, 2, 'Floor 2'), folder(4, 3, 'Closet'), folder(5, 1, 'Annex')]
const role = (id: number, part: Partial<Role> = {}): Role => ({ id, name: `Role ${id}`, description: '', built_in: false, admin: false, grants: [], permissions: [], users: 0, start_page: null, ...part })
const ROLES = [role(1, { admin: true }), role(3)]

describe('access', () => {
  it('finds what comes with a picked folder', () => {
    expect([...foldersInside(FOLDERS, [2])]).toEqual([3, 4])
    expect(foldersInside(FOLDERS, []).size).toBe(0)
  })
  it('sends only the topmost folders, and none for an administrator', () => {
    expect(accessBody({ roles: [3], scope: [2, 4, 5] }, ROLES, FOLDERS)).toEqual({ role_ids: [3], scope: [2, 5] })
    expect(accessBody({ roles: [3], scope: null }, ROLES, FOLDERS).scope).toEqual([])
    expect(accessBody({ roles: [1, 3], scope: [2] }, ROLES, FOLDERS).scope).toEqual([])
  })
  it('never lets "only some sites" with none picked mean every site', () => {
    expect(accessProblem({ roles: [3], scope: [] }, ROLES)).toMatch(/at least one site/)
    expect(accessProblem({ roles: [], scope: null }, ROLES)).toMatch(/role/)
    expect(accessProblem({ roles: [1], scope: [] }, ROLES)).toBeUndefined()
    expect(accessProblem({ roles: [3], scope: null }, ROLES)).toBeUndefined()
  })
  it('says what a role can do and where', () => {
    const permissions = [
      { key: 'problems.act', name: 'Work on problems', description: '', on_hosts: true },
      { key: 'tools.use', name: 'Use tools', description: '', on_hosts: true },
    ]
    const both = role(4, {
      grants: [
        { permissions: ['tools.use', 'problems.act'], everywhere: true, host_groups: [] },
        { permissions: ['tools.use'], everywhere: false, host_groups: [7] },
      ],
    })
    expect(grantLines(both, permissions, [{ id: 7, name: 'Servers' }])).toEqual(['Work on problems, Use tools everywhere', 'Use tools on Servers'])
    expect(grantLines(role(3), permissions, [])).toEqual(['See everything in their sites, change nothing'])
    expect(grantLines(role(1, { admin: true }), permissions, [])).toEqual(['Everything, everywhere'])
  })
  it('finds people by any name, and by role', () => {
    const p = { username: 'srivera', display_name: 'Sam Rivera', email: 'sam@example.org', roles: [{ id: 3, name: 'Viewer' }] } as Person
    expect(personMatches(p, ' RIVERA ', null)).toBe(true)
    expect(personMatches(p, 'example', 3)).toBe(true)
    expect(personMatches(p, '', 1)).toBe(false)
  })
})
