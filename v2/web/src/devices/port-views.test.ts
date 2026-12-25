import { describe, expect, it } from 'vitest'
import { amount } from '../status/graph'
import type { GraphLine, GraphValue } from '../graphs/graphs'
import { shareOf, views } from './port-views'
import { monthName, notTwice } from './ports'

const value = (metric: string, id: number): GraphValue => ({ id, host_id: 1, host: 'core-sw-01', service: '', device: true, metric, instance: 'Te1/1/1', unit: 'bps' })

describe('the page of a port', () => {
  it('offers only what is measured', () => {
    const few = ['port.discards', 'port.errors', 'port.in', 'port.out'].map(value)
    expect(views(few, { speed_bps: 1e9, kind: 'physical' }).map((v) => [v.key, v.values.map((x) => x.id)])).toEqual([
      ['bits', [2, 3]],
      ['share', [2, 3]],
      ['trouble', [1, 0]],
    ])
    expect(views(few, { speed_bps: 1e9, kind: 'virtual' }).map((v) => v.key)).toEqual(['bits', 'trouble'])
    const all = [...few, ...['port.in_errors', 'port.in_unicast'].map((m, i) => value(m, 10 + i))]
    expect(views(all, { speed_bps: null, kind: 'physical' }).map((v) => [v.key, v.values.length])).toEqual([
      ['bits', 2],
      ['trouble', 1],
      ['packets', 1],
    ])
  })
  it('shows traffic as a share of the speed', () => {
    const line: GraphLine = { ...value('port.in', 1), points: [[60, 5e8]], low: 5e8, average: 5e8, high: 1e9, p95: null }
    expect(shareOf(line, 1e9)).toMatchObject({ unit: '%', points: [[60, 50]], low: 50, high: 100, p95: null })
  })
  it('counts a bundle and its ports once', () => {
    const port = (id: number, bundle: number | null) => ({ id, bundle })
    expect(notTwice([port(1, 3), port(2, 9), port(3, null)]).map((p) => p.id)).toEqual([2, 3])
  })
  it('writes months and amounts', () => {
    expect(monthName('2026-01')).toBe('January 2026')
    expect(amount(1_310_000_000_000)).toBe('1.31 TB')
  })
})
