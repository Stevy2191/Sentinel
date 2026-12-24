import { describe, expect, it } from 'vitest'
import { byNeed, cellCount, hostsOf, worst, type Cell, type CellState, type Site } from './surveillance'

const cell = (state: CellState, hosts = 3, bad = 0): Cell => ({ tag: 5, name: 'Network', hosts, bad, state })
const site = (name: string, ...states: CellState[]): Site => ({ id: 1, name, cells: states.map((s) => cell(s)), downtime_until: null })

describe('surveillance', () => {
  it('puts the sites that need a look first', () => {
    const sites = [site('Annex', 'ok'), site('Branch', 'downtime'), site('HQ', 'ok', 'warning'), site('Warehouse', 'critical', 'ok'), site('Yard', 'ok')]
    expect(byNeed(sites).map((s) => s.name)).toEqual(['Warehouse', 'HQ', 'Annex', 'Yard', 'Branch'])
    expect(worst([])).toBe('ok')
  })

  it('counts, and leads to the hosts', () => {
    expect(cellCount(cell('critical', 18, 4))).toBe('4 / 18')
    expect(cellCount(cell('ok', 6))).toBe('6')
    expect(hostsOf(cell('ok'), 7)).toBe('/hosts?folder_id=7&tag=5')
  })
})
