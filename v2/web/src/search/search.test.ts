import { expect, it } from 'vitest'
import type { Me } from '../api/types'
import { findFolders, findPages, step } from './search'

const me = (permissions: string[]) => ({ access: { admin: false, permissions } }) as unknown as Me

it('finds pages by name and by other words', () => {
  expect(findPages('tag', me([])).map((h) => h.to)).toEqual(['/config/tags'])
  expect(findPages('my acc', me([])).map((h) => h.to)).toEqual(['/profile'])
  expect(findPages('zzz', me([]))).toEqual([])
})

it('leaves out pages the person may not open', () => {
  expect(findPages('audit', me([]))).toEqual([])
  // Everyone's tokens are for administrators, whatever else someone may do.
  expect(findPages('token', me(['settings.manage', 'users.manage']))).toEqual([])
  expect(findPages('token', { access: { admin: true, permissions: [] } } as unknown as Me).map((h) => h.to)).toEqual(['/admin/tokens'])
})

it('finds folders, with where they are', () => {
  const f = { id: 3, parent_id: 2, name: 'Server room', path: ['HQ', 'Server room'], notes: '', notes_html: '', site: null, site_id: 2, hosts: 1 }
  expect(findFolders('room', [f])).toMatchObject([{ to: '/hosts?folder_id=3', detail: 'HQ / Server room' }])
  expect(findFolders('hq', [f])).toEqual([])
})

it('steps around', () => {
  expect([step(0, -1, 3), step(2, 1, 3), step(0, 1, 0)]).toEqual([2, 0, 0])
})
