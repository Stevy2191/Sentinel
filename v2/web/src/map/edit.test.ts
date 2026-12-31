import { describe, expect, it } from 'vitest'
import { again, area, cleared, confirmed, describe as said, gridAt, isUnsaved, moves, NOTHING, portChoices, slotAt, withMore, without, type Change } from './edit'
import type { Port } from '../devices/ports'
import type { Drawing, MapChange, MapLink, Node } from './map'

const HALF = 88
const node = (id: number, row: number, column: number): Node => ({ devices: [id], tier: 'access', rect: { x: 40 + column * HALF, y: 100 + row * 90, w: 2 * HALF - 32, h: 44 } })
const drawing: Drawing = {
  width: 800,
  height: 600,
  frames: [{ site: 1, rect: { x: 20, y: 60, w: 600, h: 400 }, title: { x: 30, y: 70, w: 100, h: 16 } }],
  nodes: [node(1, 0, 0), node(2, 0, 2), node(3, 1, 1)],
  lines: [],
  captions: [],
  notes: [],
  zones: [],
  grids: [
    { ground: 'shared', x: 0, units: 4, rows: [{ row: 0, y: 10 }] },
    { ground: { site: 1 }, x: 40, units: 6, rows: [0, 1].map((row) => ({ row, y: 100 + row * 90 })) },
  ],
  half: [HALF, 32],
  plain: false,
}
const site = drawing.grids[1]
if (!site) throw new Error('no grid')
const move = (host_id: number, row = 0, column = 0): Change => ({ kind: 'move', host_id, row, column })
const change = (more: Partial<MapChange>): MapChange => ({ id: 7, kind: 'move', host_id: 1, host: 'sw-1', other_id: null, other: null, site_id: null, site: null, link_id: null, cable: false, words: '', spot: null, service_id: null, by: 'alex', at: 0, ...more })

describe('what is pending', () => {
  it('has one place and one name for each device, and any number of notes', () => {
    const note: Change = { kind: 'note', ground: 'shared', row: 0, column: 0, text: 'x' }
    const p = withMore(NOTHING, move(1), { kind: 'name', host_id: 1, name: 'a' }, move(2), note, note, move(1, 3, 3))
    expect(p.add).toEqual([{ kind: 'name', host_id: 1, name: 'a' }, move(2), note, note, move(1, 3, 3)])
    expect(NOTHING.add).toEqual([])
  })
  it('has one center', () => {
    expect(withMore(NOTHING, { kind: 'center', site_id: 1 }, move(1), { kind: 'center', site_id: 2 }).add).toEqual([move(1), { kind: 'center', site_id: 2 }])
    expect(said(change({ kind: 'center', host_id: null, host: null, site_id: 2, site: 'HQ' }))).toBe('Put HQ in the center')
  })
  it('can be taken back, saved or not', () => {
    const p = withMore(NOTHING, move(1), move(2))
    expect(isUnsaved(2 ** 39) && !isUnsaved(7)).toBe(true)
    expect(without(p, 2 ** 39 + 1)).toEqual({ add: [move(1)], remove: [] })
    expect(without(without(p, 7), 7)).toEqual({ add: p.add, remove: [7] })
    expect(cleared(p, [change({}), change({ id: 8, host_id: 2 })], { kind: 'move', host_id: 1 })).toEqual({ add: [move(2)], remove: [7] })
  })
})

describe('where things go', () => {
  it('is the nearest slot, or a new row below', () => {
    expect(gridAt(drawing, { x: 100, y: 200 })).toBe(site)
    expect(gridAt(drawing, { x: 700, y: 20 })?.ground).toBe('shared')
    expect(slotAt(drawing, site, { x: 40 + HALF * 1.4, y: 170 })).toEqual({ row: 1, column: 1 })
    expect(slotAt(drawing, site, { x: -50, y: 400 })).toEqual({ row: 2, column: 0 })
    expect(area(drawing, site, { x: 400, y: 230 }, { x: 50, y: 110 })).toEqual({ row: 0, column: 0, rows: 2, units: 5 })
  })
  it('is shared by nobody: two devices change places', () => {
    expect(moves(drawing, site, 1, { row: 1, column: 4 })).toEqual([move(1, 1, 4)])
    expect(moves(drawing, site, 1, { row: 0, column: 1 })).toEqual([move(1, 0, 2), move(2, 0, 0)])
    expect(moves(drawing, site, 1, { row: 0, column: 0 })).toEqual([])
  })
})

describe('the list', () => {
  it('says what was done', () => {
    expect(said(change({}))).toBe('Moved sw-1')
    expect(said(change({ kind: 'name', host: null, site: 'Annex', words: 'Old wing' }))).toBe('Named Annex “Old wing”')
    expect(said(change({ kind: 'link', other: 'san-01', words: 'Replication' }))).toBe('Drew “Replication”, sw-1 to san-01')
    expect(said(change({ kind: 'hide', link_id: 4, other: null }))).toBe('Hid the link sw-1 to another site')
  })
  it('gives a note back with other words', () => {
    const spot = { ground: 'shared' as const, row: 1, column: 2, rows: 1, units: 2 }
    expect(again(change({ kind: 'note', words: 'a', spot }), 'b')).toEqual({ kind: 'note', ground: 'shared', row: 1, column: 2, text: 'b' })
    expect(again(change({}), 'b')).toBeNull()
  })
})

it('a link that was worked out is confirmed with the ports that are known', () => {
  const end = (host_id: number | null, port_id: number | null) => ({ host_id, port_id, port: null, description: null, up: null })
  expect(confirmed({ a: end(1, 11), b: end(2, null) } as MapLink)).toEqual([{ kind: 'link', from: 1, to: 2, label: '', cable: true, from_port: 11 }])
  expect(confirmed({ a: end(1, 11), b: end(null, null) } as MapLink)).toEqual([])
})

it('ports that are up come first, with their speed', () => {
  const port = (id: number, name: string, oper_status: string, more = {}) => ({ id, name, description: '', kind: 'physical', gone: false, admin_status: 'up', oper_status, speed_bps: null, ...more }) as Port
  const all = [port(1, 'eth0', 'down'), port(2, 'eth1', 'up', { speed_bps: 1e10, description: 'To core' }), port(3, 'lo', 'up', { kind: 'virtual' }), port(4, 'eth2', 'up', { gone: true })]
  expect(portChoices(all)).toEqual([
    { value: '2', label: 'eth1 · To core · up, 10 Gb/s' },
    { value: '1', label: 'eth0 · down' },
  ])
})
