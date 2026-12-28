import { expect, it } from 'vitest'
import type { Folder } from '../inventory/queries'
import { chain, inheritedTags, moveTargets, toTree, type Branch } from './tree'

const f = (id: number, parent_id: number | null, name: string, site_id: number | null = null): Folder => ({
  id,
  parent_id,
  name,
  path: [],
  notes: '',
  notes_html: '',
  site: site_id === id ? { address: null, latitude: null, longitude: null, networks: [] } : null,
  site_id,
  hosts: 0,
})
const ALL = [f(1, null, 'All hosts'), f(2, 1, 'HQ', 2), f(3, 1, 'Annex', 3), f(4, 2, 'Rack 10', 2), f(5, 2, 'Rack 9', 2), f(6, 1, 'Region')]

const names = (b: Branch[]): unknown[] => b.map((x) => (x.children.length ? [x.folder.name, names(x.children)] : x.folder.name))

it('builds the tree by name', () => {
  expect(names(toTree(ALL))).toEqual([['All hosts', ['Annex', ['HQ', ['Rack 9', 'Rack 10']], 'Region']]])
})

it('starts at the sites someone is limited to', () => {
  expect(names(toTree([f(2, 1, 'HQ', 2), f(4, 2, 'Rack 10', 2)]))).toEqual([['HQ', ['Rack 10']]])
})

it('says where a folder can go', () => {
  const to = (id: number) => moveTargets(ALL, ALL.find((x) => x.id === id) as Folder).map((x) => x.name)
  expect(to(2)).toEqual(['Region'])
  expect(to(4)).toEqual(['All hosts', 'Annex', 'Rack 9', 'Region'])
  expect(to(6)).toEqual(['HQ', 'Annex', 'Rack 10', 'Rack 9'])
})

it('takes the nearest folder’s tag', () => {
  const [rack, hq, top] = chain(ALL, 4) as [Folder, Folder, Folder]
  const tag = (group_id: number, choice: string) => ({ group_id, group: `g${group_id}`, choice_id: 1, choice })
  const tags = inheritedTags([
    { folder: rack, tags: [tag(2, 'high')] },
    { folder: hq, tags: [tag(2, 'low'), tag(1, 'production')] },
    { folder: top, tags: [] },
  ])
  expect(tags.map((t) => [t.choice, t.from.name])).toEqual([
    ['production', 'HQ'],
    ['high', 'Rack 10'],
  ])
})
