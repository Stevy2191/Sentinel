import { describe, expect, it } from 'vitest'
import type { MapLink } from './map'
import { looksOf, type SitesMap } from './sites'
import { alongTrunks, ratesOf, siteFlows } from './traffic'

const NOW = 1_800_000_000
const cable = (id: number, a: number, b: number, more: Partial<MapLink> = {}): MapLink => ({
  id,
  a: { host_id: a, port_id: null, port: null, description: null, up: true },
  b: { host_id: b, port_id: null, port: null, description: null, up: true },
  basis: 'both_ends',
  sources: ['lldp'],
  state: 'up',
  faded: false,
  speed_bps: 1e9,
  forward_bps: 300,
  back_bps: 20,
  used: 1,
  errors: 0,
  read_at: NOW - 60,
  last_seen: NOW,
  change_id: null,
  label: null,
  line: false,
  service: null,
  redundancy: null,
  ...more,
})

describe('traffic between two boxes', () => {
  it('is that of all cables, whichever way they were found', () => {
    expect(ratesOf([cable(1, 1, 2), cable(2, 2, 1)], NOW, (l) => l.a.host_id === 1)).toEqual({ forward: 320, back: 320 })
  })
  it('is not known when nothing was read lately, or the cable is down', () => {
    for (const more of [{ read_at: null }, { read_at: NOW - 3600 }, { state: 'down' as const }, { forward_bps: 0, back_bps: null }]) expect(ratesOf([cable(1, 1, 2, more)], NOW, () => true)).toBeNull()
  })
})

const at = (...xy: Array<[number, number]>) => xy.map(([x, y]) => ({ x, y }))
const TRUNKS = [at([100, 40], [100, 200]), at([20, 60], [180, 60]), at([20, 200], [180, 200])]

describe('traffic between sites', () => {
  it('goes over the shared lines', () => {
    expect(alongTrunks(TRUNKS, { x: 100, y: 40 }, { x: 20, y: 200 })).toEqual(at([100, 40], [100, 200], [20, 200]))
    expect(alongTrunks(TRUNKS, { x: 100, y: 40 }, { x: 300, y: 200 })).toBeNull()
  })
  it('counts from the main site, over cables and circuits', () => {
    const box = (site: number, x: number, y: number) => ({ site, rect: { x, y, w: 80, h: 40 }, through: site === 1 ? null : 1 })
    const site = (id: number) => ({ id, name: `Branch ${id}`, label: null, head_id: id * 10, head: null, state: 'up' as const, since: null, devices: 1, down: 0, downtime: false, latency_ms: null, on_backup: false })
    const map: SitesMap = {
      id: 1,
      name: 'All hosts',
      drawing: { width: 0, height: 0, main: 1, rows: true, small: false, boxes: [box(1, 60, 0), box(2, -20, 80), box(3, 140, 220)], internet: { x: 0, y: 10, w: 30, h: 20 }, internet_path: at([30, 20], [60, 20]), internet_label: null, trunks: TRUNKS, lines: [{ a: 1, b: 2, path: at([20, 60], [20, 80]), label: null }, { a: 1, b: 3, path: at([180, 200], [180, 220]), label: null }], more: 0, not_linked: null, plain: false },
      sites: [1, 2, 3].map(site),
      links: [
        { a: 1, b: 2, links: [cable(1, 20, 10)], circuits: [] },
        { a: 1, b: 3, links: [], circuits: [{ id: 1, site_id: 3, name: 'MPLS', provider: '', used_for: 'primary', state: 'up', speed_bps: 1e6, used: 1, in_bps: 7000, out_bps: 500, host_id: null, host: null, port: null, link_id: null }] },
      ],
      hosts: [10, 20, 30].map((id) => ({ id, name: '', site_id: id / 10 })),
      internet: [cable(-5, 0, 10, { forward_bps: 90, back_bps: 9 })],
      now: NOW,
    }
    const { lines, rates, internet } = siteFlows(map, looksOf(map, 'use'))
    expect(rates).toEqual([{ forward: 20, back: 300 }, { forward: 7000, back: 500 }])
    expect(internet).toEqual({ forward: 90, back: 9 })
    expect(lines.slice(1, 2)).toEqual([
      { path: at([100, 40], [100, 200], [180, 200], [180, 220]), trunk: 0, tone: 'ok', rates: { forward: 7000, back: 500 }, gray: 2 },
    ])
  })
})
