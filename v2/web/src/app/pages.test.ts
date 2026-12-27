import { expect, it } from 'vitest'
import { groupOf, menuPageOf, PAGES } from './pages'

const page = (path: string) => PAGES.find((p) => p.path === path)

it('finds the menu item of a page without one', () => {
  expect(menuPageOf(page('/hosts'))?.path).toBe('/hosts')
  expect(menuPageOf(page('/config/hosts/new'))?.path).toBe('/hosts')
  // Two steps up.
  expect(menuPageOf(page('/config/nagios/compare'))?.path).toBe('/hosts')
  expect(groupOf(page('/config/hosts/several'))).toBe('Monitor')
  expect(groupOf(page('/profile'))).toBeUndefined()
})

it('names a parent that exists', () => {
  for (const p of PAGES) if (p.parent) expect(page(p.parent), p.path).toBeDefined()
})
