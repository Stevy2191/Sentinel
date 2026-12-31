import { expect, test } from 'vitest'
import { alsoGoes, type Deletion } from './deletion'

const nothing: Deletion = { folders: [], circuits: [], install_tokens: [], discovery: [], in_the_way: [] }

test('says what else goes, and nothing when nothing does', () => {
  expect(alsoGoes(nothing)).toEqual([])
  expect(alsoGoes({ ...nothing, circuits: ['Fiber'], install_tokens: ['Servers', 'Lab'], discovery: ['Weekly'] })).toEqual([
    'This circuit is deleted too: Fiber',
    'These agent install tokens stop working: Servers, Lab',
    'This in Discovery no longer puts devices here: Weekly',
  ])
})
