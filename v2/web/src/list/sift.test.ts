import { describe, expect, it } from 'vitest'
import { NONE, arrange, optionsOf, sift, sizes, type Facet, type Sifting } from './sift'

interface Row {
  at: string
  name: string
  scan: string | null
  kind: string
}
const row = (at: string, name: string, scan: string | null, kind = 'switch'): Row => ({ at, name, scan, kind })
const ROWS = [row('10.20.10.4', 'core', 'HQ'), row('10.20.9.7', 'cam', 'Site 10', 'camera'), row('10.20.9.12', 'edge', 'Site 2'), row('10.20.1.1', 'old', null)]
const scan: Facet<Row> = { key: 'scan', label: 'Scan', none: 'No scan', of: (r) => (r.scan ? { key: r.scan, name: r.scan } : null) }
const kind: Facet<Row> = { key: 'kind', label: 'Kind', of: (r) => ({ key: r.kind, name: r.kind }) }
const by = (change: Partial<Sifting<Row>> = {}): Sifting<Row> => ({ search: (r) => [r.at, r.name], facets: [scan, kind], q: '', chosen: {}, ...change })
const names = (rows: Row[]) => rows.map((r) => r.name)

describe('a list that is all in the page', () => {
  it('finds each word anywhere in the row', () => {
    expect(names(sift(ROWS, by({ q: '  EDGE 10.20 ' })))).toEqual(['edge'])
    expect(sift(ROWS, by({ q: 'edge core' }))).toEqual([])
  })
  it('lets through what fits every filter, and what has none', () => {
    expect(names(sift(ROWS, by({ chosen: { scan: 'Site 10', kind: 'camera' } })))).toEqual(['cam'])
    expect(names(sift(ROWS, by({ chosen: { scan: NONE } })))).toEqual(['old'])
  })
  it('counts what each choice would show with the other filters', () => {
    expect(optionsOf(ROWS, by({ chosen: { kind: 'switch' } }), scan).map((o) => [o.name, o.rows])).toEqual([['HQ', 1], ['Site 2', 1], ['No scan', 1]])
    // The chosen one stays, or nobody could see what hides the rest.
    expect(optionsOf(ROWS, by({ chosen: { kind: 'switch', scan: 'Site 10' } }), scan)).toContainEqual({ value: 'Site 10', name: 'Site 10', rows: 0 })
  })
  it('sorts addresses as numbers', () => {
    expect(arrange(ROWS, (r) => r.at, { key: 'at', dir: 'asc' }).map((r) => r.at)).toEqual(['10.20.1.1', '10.20.9.7', '10.20.9.12', '10.20.10.4'])
  })
  it('keeps groups together, by name, with none at the end', () => {
    const down = arrange(ROWS, (r) => r.at, { key: 'at', dir: 'desc' }, scan)
    expect(names(down)).toEqual(['core', 'edge', 'cam', 'old'])
    expect(sizes(ROWS, kind).get('switch')).toBe(3)
  })
})
