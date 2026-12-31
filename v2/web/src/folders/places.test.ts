import { expect, it } from 'vitest'
import type { Folder } from '../inventory/queries'
import { toPlaces } from './places'

const f = (id: number, path: string[], site_id: number | null = null): Folder => ({
  id,
  parent_id: id === 1 ? null : 1,
  name: path.at(-1) ?? 'All hosts',
  path,
  notes: '',
  notes_html: '',
  site: site_id === id ? { address: null, latitude: null, longitude: null, networks: [] } : null,
  site_id,
  hosts: 0,
})
const TOP = f(1, [])
const HQ = f(2, ['HQ'], 2)
const FLOOR = f(3, ['HQ', 'Floor 2'], 2)
const CLOSET = f(4, ['HQ', 'Floor 2', 'Closet'], 2)
const REGION = f(5, ['Region'])
const ANNEX = f(6, ['Region', 'Annex'], 6)

const seen = (folders: Folder[], allow?: (x: Folder) => boolean) => toPlaces(folders, allow).map((p) => [p.label, ...p.folders.map((x) => x.label)])

it('puts folders under their site', () => {
  expect(seen([TOP, HQ, FLOOR, CLOSET, REGION, ANNEX])).toEqual([
    ['No site', 'All hosts', 'Region'],
    ['Annex', 'Directly in Annex'],
    ['HQ', 'Directly in HQ', 'Floor 2', 'Floor 2 / Closet'],
  ])
})

it('keeps a site whose folders can be chosen while it cannot', () => {
  expect(seen([TOP, HQ, FLOOR, ANNEX], (x) => x === FLOOR)).toEqual([['HQ', 'Floor 2']])
})

it('shows folders of a site someone may not see', () => {
  expect(seen([FLOOR, ANNEX])).toEqual([
    ['Other folders', 'HQ / Floor 2'],
    ['Annex', 'Directly in Annex'],
  ])
})

it('tells sites with the same name apart', () => {
  expect(seen([TOP, ANNEX, f(7, ['West', 'Annex'], 7)]).map(([label]) => label)).toEqual(['No site', 'Region / Annex', 'West / Annex'])
})
