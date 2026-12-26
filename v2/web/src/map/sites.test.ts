import { describe, expect, it } from 'vitest'
import type { MapLink, SiteCircuit } from './map'
import { inTrouble, looksOf, rowsOf, rowsWith, showsOf, type SiteOnMap, type SitesMap } from './sites'

const NOW = 1_800_000_000
const site = (id: number, more: Partial<SiteOnMap> = {}): SiteOnMap => ({ id, name: `Branch ${id}`, label: null, head_id: id * 10, head: `br${id}-l3-01`, state: 'up', since: NOW - 840, devices: 24, down: 0, downtime: false, latency_ms: 6.2, on_backup: false, ...more })
const cable = (id: number, a: number, b: number, more: Partial<MapLink> = {}): MapLink => ({
  id,
  a: { host_id: a, port_id: a + 1, port: '0/48', description: null, up: null },
  b: { host_id: b, port_id: b + 1, port: '1/0/7', description: null, up: null },
  basis: 'both_ends',
  sources: ['lldp'],
  state: 'up',
  faded: false,
  speed_bps: 1e9,
  forward_bps: 0,
  back_bps: 0,
  used: 43,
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
const circuit = (id: number, site_id: number, more: Partial<SiteCircuit> = {}): SiteCircuit => ({ id, site_id, name: 'MPLS', provider: 'Provider A', used_for: 'primary', state: 'up', speed_bps: 2e8, used: 20, in_bps: 4e7, out_bps: 5e6, host_id: null, host: null, port: null, link_id: null, ...more })
/** Every site hangs from the first. */
const map = (sites: SiteOnMap[], links: SitesMap['links']): SitesMap => ({
  id: 1,
  name: 'All hosts',
  drawing: { width: 0, height: 0, main: 1, rows: true, small: false, boxes: sites.map((s) => ({ site: s.id, rect: { x: 0, y: 0, w: 1, h: 1 }, through: s.id === 1 ? null : 1 })), internet: null, internet_path: [], internet_label: null, trunks: [], lines: links.map((l) => ({ a: l.a, b: l.b, path: [], label: null })), more: 0, not_linked: null, plain: false },
  sites,
  links,
  hosts: sites.map((s) => ({ id: s.id * 10, name: s.head ?? '', site_id: s.id })),
  internet: [],
  now: NOW,
})
const one = (s: Partial<SiteOnMap>, links: MapLink[], circuits: SiteCircuit[] = []) => map([site(1), site(2, s)], [{ a: 1, b: 2, links, circuits }])
const look = (m: SitesMap) => looksOf(m, 'use').sites.get(2)

describe('a site on the map', () => {
  it('says how it is reached', () => {
    expect(look(one({}, [cable(1, 20, 10)]))).toMatchObject({ icon: '✓', tone: 'ok', what: 'br2-l3-01 · 24 devices', link: ['1G · 43% · 6 ms', '1G · 43%', '43%'] })
  })
  it('counts what was ordered, not what the port could do', () => {
    expect(look(one({}, [cable(5, 20, 10)], [circuit(1, 2, { link_id: 5, used: 91 })]))).toMatchObject({ tone: 'warn', linkTone: 'crit', link: ['200M · 91% · 6 ms', '200M · 91%', '91%'] })
  })
  it('follows a tunnel only where nothing else is known', () => {
    const tunnel = cable(9, 20, 10, { sources: ['vpn'], state: 'down', speed_bps: null, used: null })
    expect(look(one({}, [cable(1, 20, 10), tunnel]))).toMatchObject({ tone: 'ok', link: ['1G · 43% · 6 ms', '1G · 43%', '43%'] })
    expect(look(one({}, [tunnel]))).toMatchObject({ tone: 'warn', linkTone: 'crit' })
    // The list has both.
    expect(rowsOf(one({}, [cable(1, 20, 10), tunnel])).map((r) => r.state.word)).toEqual(['Down', 'Up'])
  })
  it('is red only when it is down itself', () => {
    const down = one({ state: 'down', latency_ms: null }, [cable(1, 20, 10)])
    expect(look(down)).toMatchObject({ icon: '✕', tone: 'crit', link: ['down 14 min'] })
    expect(looksOf(down, 'use').lines[0]).toMatchObject({ tone: 'crit', dash: 'broken' })
    expect(look(one({ down: 3 }, [cable(1, 20, 10)]))).toMatchObject({ tone: 'warn', what: '3 of 24 devices down' })
    expect(look(one({ state: 'down', downtime: true }, [cable(1, 20, 10)]))).toMatchObject({ tone: 'muted' })
  })
  it('says when it runs on its backup, with the numbers of that', () => {
    const both = [circuit(1, 2, { state: 'down', used: null }), circuit(2, 2, { used_for: 'backup', speed_bps: 5e7, used: 34 })]
    expect(look(one({ on_backup: true }, [], both))).toMatchObject({ icon: '▲', tone: 'warn', link: ['backup · 34% · 6 ms', 'backup · 34%', 'backup · 34%', 'backup'] })
    // A backup that waits says nothing about the way there.
    expect(look(one({}, [], [circuit(1, 2), circuit(2, 2, { used_for: 'backup', state: 'down' })]))).toMatchObject({ tone: 'ok', link: ['200M · 20% · 6 ms', '200M · 20%', '20%'] })
  })
  it('stands in the list of problems, the worst first', () => {
    const m = map([site(1), site(2, { down: 1 }), site(3), site(4, { state: 'down' })], [])
    expect(inTrouble(m, looksOf(m, 'use').sites).map((s) => s.id)).toEqual([4, 2])
  })
})

describe('the list of links', () => {
  it('goes from the site to the main one, problems first', () => {
    const m = map(
      [site(1), site(2), site(3, { state: 'down', latency_ms: null })],
      [
        { a: 1, b: 2, links: [cable(1, 20, 10)], circuits: [] },
        { a: 1, b: 3, links: [], circuits: [circuit(1, 3)] },
      ],
    )
    const rows = rowsOf(m)
    expect(rows.map((r) => [r.site.id, r.state.word, r.from.host?.name, r.to.host?.name, r.to.site?.id, r.latency])).toEqual([
      [3, 'Down 14 min', undefined, undefined, 1, null],
      [2, 'Up', 'br2-l3-01', 'br1-l3-01', 1, 6.2],
    ])
    expect(rowsWith(rows, 'provider a').map((r) => r.site.id)).toEqual([3])
    expect(rowsWith(rows, 'branch 2').map((r) => r.site.id)).toEqual([2])
  })
})

it('opens with the sites when there are many', () => {
  expect([showsOf(1, 'sites', 'sites'), showsOf(4, null, null), showsOf(5, null, null), showsOf(40, null, 'devices'), showsOf(2, 'links', 'devices'), showsOf(9, 'x', null)]).toEqual(['devices', 'devices', 'sites', 'devices', 'links', 'sites'])
})
