import { describe, expect, it } from 'vitest'
import { beside, pathOf } from './bend'
import { dashes, flowsOf, rateWords, rowsOf, shortRate, speedOf, PERIOD, type FlowLine } from './flow'
import type { Point } from './map'

const at = (...xy: Array<[number, number]>): Point[] => xy.map(([x, y]) => ({ x, y }))
const line = (path: Point[], forward: number, back = 0, more: Partial<FlowLine> = {}): FlowLine => ({ path, trunk: null, tone: 'ok', rates: { forward, back }, ...more })

describe('traffic on lines', () => {
  it('adds up where lines share the way', () => {
    const left = line(at([100, 0], [100, 50], [0, 50], [0, 100]), 300, 10, { trunk: 1 })
    const right = line(at([100, 0], [100, 50], [200, 50], [200, 100]), 40, 5, { trunk: 1, tone: 'warn' })
    const further = line(at([100, 0], [100, 50], [300, 50], [300, 100]), 2, 1, { trunk: 1 })
    const flows = flowsOf([left, right, further]).map(({ path, forward, back, tone }) => ({ path, forward, back, tone }))
    expect(flows).toHaveLength(5)
    expect(flows).toContainEqual({ path: at([100, 0], [100, 34]), forward: 342, back: 16, tone: 'warn' })
    expect(flows).toContainEqual({ path: at([100, 34], [100, 50], [0, 50], [0, 100]), forward: 300, back: 10, tone: 'ok' })
    expect(flows).toContainEqual({ path: at([100, 34], [100, 50], [200, 50]), forward: 42, back: 6, tone: 'warn' })
    expect(flows).toContainEqual({ path: at([200, 50], [300, 50], [300, 100]), forward: 2, back: 1, tone: 'ok' })
  })
  it('lets lines curve out of a trunk, from under it', () => {
    const [off, on, trunk] = flowsOf([line(at([0, 0], [50, 0], [50, 60]), 5, 0, { trunk: 1 }), line(at([0, 0], [90, 0]), 5, 0, { trunk: 1 })])
    expect(trunk?.path).toEqual(at([0, 0], [50, 0]))
    expect([off?.path, on?.path]).toEqual([at([34, 0], [50, 0], [50, 60]), at([50, 0], [90, 0])])
  })
  it('keeps a shared line gray', () => {
    const flows = flowsOf([line(at([0, 0], [50, 0], [50, 60]), 5, 0, { trunk: 1, tone: 'crit', gray: 1 })])
    expect(flows.map((f) => [f.tone, f.path])).toEqual([['crit', at([34, 0], [50, 0], [50, 60])], ['muted', at([0, 0], [34, 0])]])
  })
  it('turns lines around that share the way from their other end', () => {
    const [flow] = flowsOf([line(at([0, 0], [0, 50], [50, 50]), 7, 1, { trunk: 1 }), line(at([90, 50], [0, 50], [0, 0]), 20, 3, { trunk: 1 })]).filter((f) => f.path[0]?.y === 0)
    expect(flow).toMatchObject({ forward: 10, back: 21 })
  })
  it('stays still without traffic', () => {
    expect(flowsOf([line(at([0, 0], [0, 50]), 0), line(at([9, 0], [9, 50]), 5, 0, { rates: null })])).toEqual([])
  })
  it('is wider and faster with more, as far as there is room', () => {
    const wide = (forward: number, back: number, room = 12) => rowsOf({ forward, back, room })
    expect(wide(35e3, 18e3)).toEqual({ forward: 1, back: 1 })
    expect(wide(4e6, 361e6)).toEqual({ forward: 1, back: 2 })
    expect(wide(5e9, 5e9, 8)).toEqual({ forward: 1, back: 1 })
    expect(wide(5e9, 0)).toEqual({ forward: 2, back: 0 })
    const steps = [1, 1e3, 1e5, 1e7, 1e9, 1e10]
    for (const of of [speedOf, (bps: number) => dashes(bps).length]) {
      const all = steps.map(of)
      expect(all).toEqual([...all].sort((a, b) => a - b))
    }
  })
  it('does not touch the line beside it', () => {
    const [a, b] = flowsOf([line(at([0, 0], [0, 50]), 5e9, 5e9), line(at([8, 20], [8, 90]), 5e9, 5e9)])
    expect([a?.room, b?.room]).toEqual([8, 8])
    const [alone] = flowsOf([line(at([0, 0], [0, 50]), 1), line(at([8, 60], [8, 90]), 1)])
    expect(alone?.room).toBe(12)
  })
  it('repeats without a seam', () => {
    for (const bps of [1, 5e5, 361e6, 1e11]) {
      const dash = dashes(bps)
      expect(dash.reduce((sum, n) => sum + n, 0)).toBe(PERIOD)
      expect(Math.min(...dash)).toBeGreaterThan(0)
    }
  })
  it('keeps its distance around corners', () => {
    const corner = at([0, 0], [0, 50], [50, 50])
    expect(beside(corner, 3)).toEqual(at([-3, 0], [-3, 53], [50, 53]))
    expect(pathOf(corner)).toBe('M0 0L0 34A16 16 0 0 0 16 50L50 50')
    expect(pathOf(corner, 3)).toBe('M-3 0L-3 34A19 19 0 0 0 16 53L50 53')
    expect(pathOf(corner, -3)).toBe('M3 0L3 34A13 13 0 0 0 16 47L50 47')
  })
  it('is less round where there is little room', () => {
    expect(pathOf(at([0, 0], [0, 50], [8, 50], [8, 90]))).toBe('M0 0L0 46A4 4 0 0 0 4 50L4 50A4 4 0 0 1 8 54L8 90')
  })
})

describe('how much goes each way', () => {
  it('is short', () => {
    expect([0, 560, 35_500, 3_960_000, 361e6, 9.96e9].map(shortRate)).toEqual(['0', '<1k', '36k', '4M', '361M', '10G'])
  })
  it('is told from where the boxes stand', () => {
    const box = (x: number, y: number) => ({ x, y, w: 100, h: 40 })
    const rates = { forward: 361e6, back: 4e6 }
    expect(rateWords(rates, box(0, 0), box(0, 100))).toBe('↓361M ↑4M')
    expect(rateWords(rates, box(0, 100), box(0, 0))).toBe('↓4M ↑361M')
    expect(rateWords(rates, box(200, 0), box(0, 0))).toBe('→4M ←361M')
  })
})
