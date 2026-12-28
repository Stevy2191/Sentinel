import { describe, expect, it } from 'vitest'
import { listQuery, nextSort, readList, writeList } from './list-state'

const read = (q: string) => readList(new URLSearchParams(q), ['q', 'state'], ['name', 'since'])

describe('list state in the address', () => {
  it('reads and writes the same thing', () => {
    const q = 'q=core+sw&state=down%2Cunreachable&sort=since&dir=desc&page=3'
    expect(writeList(read(q), true).toString()).toBe(q)
    expect(writeList(read(q)).toString()).not.toContain('page')
  })
  it('ignores what it does not know', () => {
    expect(read('sort=password&page=-2&evil=1')).toEqual({ filters: { q: '', state: '' }, sort: null, page: 1 })
    expect(read('page=1.5').page).toBe(1)
  })
  it('asks the server for one page', () => {
    expect(listQuery(read('state=up'))).toBe('state=up&limit=50')
    expect(listQuery(read('page=3'))).toBe('limit=50&offset=100')
  })
  it('sorts up, down, then as before', () => {
    const up = nextSort(null, 'name')
    const down = nextSort(up, 'name')
    expect([up?.dir, down?.dir, nextSort(down, 'name')]).toEqual(['asc', 'desc', null])
    expect(nextSort(down, 'since')).toEqual({ key: 'since', dir: 'asc' })
  })
  it('changes something with every click on the column it is sorted by anyway', () => {
    const usual = { key: 'since', dir: 'desc' } as const
    const up = nextSort(null, 'since', usual)
    expect(up).toEqual({ key: 'since', dir: 'asc' })
    expect(nextSort(up, 'since', usual)).toBeNull()
    expect(nextSort(usual, 'since', usual)).toEqual(up)
    expect(nextSort(null, 'name', usual)).toEqual({ key: 'name', dir: 'asc' })
  })
})
