import { describe, expect, it } from 'vitest'
import { around, boxLook, cut, cutName, endsOf, find, inOrder, lineLook, odd, openWhich, saidBy, waits, shortSpeed, wholeOf, type Line, type MapChoice, type MapDevice, type MapLink, type NetworkMap, type Node } from './map'
import { atLeast, between, fitted, pinched, zoomed } from './use-zoom'

const NOW = 1_800_000_000
const device = (id: number, more: Partial<MapDevice> = {}): MapDevice => ({ id, name: `sw-${id}`, label: null, kind: 'switch', site_id: 1, vlan: null, address: `10.20.0.${id}`, state: 'up', since: NOW - 840, health: 'ok', stations: 0, access_points: 0, servers: 0, hypervisors: 0, runs_at: null, ...more })
const link = (id: number, a: number | null, b: number | null, more: Partial<MapLink> = {}): MapLink => ({
  id,
  a: { host_id: a, port_id: null, port: null, description: null, up: null },
  b: { host_id: b, port_id: null, port: null, description: null, up: null },
  basis: 'both_ends',
  sources: ['lldp'],
  state: 'up',
  faded: false,
  speed_bps: 1e10,
  forward_bps: 0,
  back_bps: 0,
  used: 22,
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
const node = (devices: number[], tier: Node['tier'] = 'access'): Node => ({ devices, tier, rect: { x: 0, y: 0, w: 100, h: 46 } })
const line = (links: number[], trunk: number | null = null): Line => ({ links, trunk, from: 0, to: 1, standby: false, pair: false, path: [], label: null })
const by = (...d: MapDevice[]) => new Map(d.map((x) => [x.id, x]))

describe('lines', () => {
  it('are colored by the busier direction', () => {
    const look = (used: number) => lineLook([link(1, 1, 2, { used })], 'use', NOW).tone
    expect([0, 69.9, 70, 90, 90.1].map(look)).toEqual(['ok', 'ok', 'warn', 'warn', 'crit'])
    expect(lineLook([link(1, 1, 2), link(2, 1, 2, { used: 86 })], 'use', NOW).words).toEqual(['86% · 2×10G', '86%'])
    expect(lineLook([link(1, 1, 2, { errors: 0.4 })], 'errors', NOW)).toMatchObject({ tone: 'warn', words: ['0.4/s'] })
  })
  it('say what is down before anything else', () => {
    const down = link(1, 1, 2, { state: 'down' })
    expect(lineLook([down], 'use', NOW)).toEqual({ tone: 'crit', dash: 'broken', words: ['down'] })
    expect(lineLook([down, link(2, 1, 2)], 'errors', NOW)).toEqual({ tone: 'crit', dash: null, words: ['1 of 2 down'] })
  })
  it('never show an old reading or a guess as certain', () => {
    expect(lineLook([link(1, 1, 2, { read_at: NOW - 3600 })], 'use', NOW)).toEqual({ tone: 'muted', dash: null, words: ['10G'] })
    expect(lineLook([link(1, 1, 2, { basis: 'worked_out' })], 'use', NOW)).toMatchObject({ tone: 'ok', dash: 'guess', words: ['? 22% · 10G', '? 22%'] })
    expect(lineLook([link(1, 1, 2, { faded: true })], 'use', NOW)).toMatchObject({ tone: 'muted' })
  })
  it('that nobody has seen say what they are, and give way to a real one', () => {
    const reached = link(1, 1, 2, { basis: 'reached', sources: ['person'], state: 'unknown', speed_bps: null, used: null, read_at: null })
    expect(lineLook([reached], 'use', NOW)).toEqual({ tone: 'muted', dash: 'reached', words: ['reached through'] })
    // In one line with others, as those of a folded box are.
    expect(lineLook([reached, link(2, 1, 3)], 'use', NOW)).toEqual(lineLook([link(2, 1, 3)], 'use', NOW))
    expect(saidBy(reached)).toBe('By hand, on the page of the host')
  })
  it('of a trunk come together, the worst last', () => {
    const looks = [['ok'], ['crit'], ['ok'], ['muted'], ['warn']].map(([tone]) => ({ tone: tone as 'ok', dash: null, words: [] }))
    expect(inOrder([line([1]), line([2], 7), line([3], 7), line([4]), line([5])], looks)).toEqual([[3], [0], [4], [2, 1]])
  })
  it('of a trunk that are not certain do not hide one that is', () => {
    const looks = (['guess', null, 'guess'] as const).map((dash, i) => ({ tone: i === 0 ? ('warn' as const) : ('ok' as const), dash, words: [] }))
    expect(inOrder([line([1], 7), line([2], 7), line([3], 7)], looks)).toEqual([[2, 0, 1]])
  })
  it('that are a backup are thin until they are in use', () => {
    const standby = { ...line([1]), standby: true }
    expect([waits(line([1]), [link(1, 1, 2)]), waits(standby, [link(1, 1, 2, { redundancy: 'standby' })]), waits(standby, [link(1, 1, 2, { redundancy: 'in_use' })]), waits({ ...line([1]), pair: true }, [])]).toEqual([false, true, false, true])
  })
  it('that were drawn are blue, or as their service', () => {
    const drawn = (more: Partial<MapLink> = {}) => link(1, 1, 2, { line: true, label: 'Replication', speed_bps: null, used: null, read_at: null, ...more })
    expect(lineLook([drawn()], 'use', NOW)).toEqual({ tone: 'drawn', dash: 'drawn', words: ['Replication'] })
    expect(lineLook([drawn({ state: 'down' })], 'errors', NOW)).toEqual({ tone: 'crit', dash: 'broken', words: ['Replication · down', 'down'] })
    // A cable with a name is still a cable.
    expect(lineLook([link(1, 1, 2, { label: 'Ring' })], 'use', NOW).words).toEqual(['Ring · 22% · 10G', '22% · 10G', '22%'])
  })
  it('have short speeds', () => expect([1e10, 2.5e9, 1e8].map(shortSpeed)).toEqual(['10G', '2.5G', '100M']))
})

describe('boxes', () => {
  it('say what is on a device, or what is wrong', () => {
    const look = (more: Partial<MapDevice>, addresses = false) => {
      const { icon, more: second, tone } = boxLook(node([1]), by(device(1, more)), { addresses }, NOW)
      return [icon, second, tone]
    }
    expect(look({ stations: 38, access_points: 8 })).toEqual(['✓', '38 dev. · 8 APs', 'ok'])
    expect(look({ stations: 1 })).toEqual(['✓', '1 device', 'ok'])
    expect(look({ stations: 30, servers: 22 })).toEqual(['✓', '22 servers', 'ok'])
    expect(look({ stations: 9, servers: 3, hypervisors: 2 })).toEqual(['✓', '3 servers · 2 hypervisors', 'ok'])
    expect(look({ kind: 'hypervisor' })).toEqual(['✓', 'hypervisor', 'ok'])
    expect(look({ kind: 'hypervisor' }, true)).toEqual(['✓', '10.20.0.1', 'ok'])
    expect(look({ state: 'down' })).toEqual(['▼', 'down 14 min', 'crit'])
    expect(look({ state: 'unreachable' }, true)).toEqual(['?', 'unreachable', 'unkn'])
    expect(look({ health: 'warning' }, true)).toEqual(['▲', '10.20.0.1', 'warn'])
    expect(look({ state: 'down', health: 'downtime' })[2]).toBe('muted')
  })
  it('that are folded never hide trouble', () => {
    const look = (...d: MapDevice[]) => boxLook(node(d.map((x) => x.id)), by(...d), { addresses: false }, NOW)
    expect(look(device(1), device(2))).toMatchObject({ name: '+ 2 more', more: 'all OK', tone: 'ok' })
    expect(look(device(1), device(2, { state: 'down' }))).toMatchObject({ more: '1 down', tone: 'crit' })
    expect(look(device(1), device(2, { health: 'warning' }))).toMatchObject({ more: '1 with a problem', tone: 'warn' })
  })
  it('shorten names in the middle, other words at the end', () => {
    expect([cutName('library-acc-02', 60, 12), cutName('sw', 60, 12), cut('unreachable', 60, 12)]).toEqual(['libr…c-02', 'sw', 'unreacha…'])
    // Wide letters need more room, and no letter is cut in two.
    expect([cutName('WWWWWWWW-01', 60, 12), cutName('本社ネットワーク', 60, 12), cut('📡📡📡📡📡📡', 60, 12)]).toEqual(['WWW…01', '本社…ーク', '📡📡📡📡…'])
  })
})

describe('a map', () => {
  const map = {
    drawing: { nodes: [node([-1], 'internet'), node([1], 'core'), node([2], 'distribution'), node([3, 4])], lines: [] },
    devices: [device(1, { servers: 2, hypervisors: 1 }), device(2, { name: 'Annex-Dist' }), device(3, { stations: 5, access_points: 1 }), device(4, { stations: 7 })],
    links: [link(-9, null, 1, { basis: 'port' }), link(1, 1, 2), link(2, 3, 2), link(3, 2, 4)],
  } as unknown as NetworkMap

  it('knows what is above and behind a device', () => {
    expect(around(map, 2)).toMatchObject({ up: [{ id: 1 }], switches: 2, access_points: 1, servers: 0, stations: 12 })
    expect(around(map, 1)).toMatchObject({ up: [{ id: -9 }], switches: 3, servers: 2, hypervisors: 1 })
    expect(around(map, 4)).toMatchObject({ up: [{ id: 3 }], beside: [], switches: 0, stations: 7 })
  })
  it('is searched by name and address', () => {
    expect(find(map, 'annex').map((d) => d.id)).toEqual([2])
    expect(find(map, '10.20.0.3').map((d) => d.id)).toEqual([3])
    expect(find(map, ' ')).toEqual([])
  })
  it('opens where the address says, else the last one, else the largest', () => {
    const c = (id: number, devices: number) => ({ id, name: '', is_site: true, above: [], sites: 0, devices, down: 0 })
    const all = [c(1, 4), c(2, 9), c(3, 1)]
    expect([openWhich(all, 3, 1), openWhich(all, 99, 1), openWhich(all, null, null), openWhich([], 1, 1)].map((x) => x?.id)).toEqual([3, 1, 2, undefined])
  })
})

describe('zoom', () => {
  it('fits all of it in the middle', () => {
    expect(fitted({ w: 1024, h: 524 }, { x: 0, y: 0, w: 2000, h: 500 })).toEqual({ scale: 0.5, x: 12, y: 137 })
    expect(fitted({ w: 1024, h: 1024 }, { x: 0, y: 0, w: 100, h: 100 }).scale).toBe(1.35)
  })
  it('keeps what is under the pointer there', () => {
    const c = zoomed({ scale: 1, x: 10, y: 20 }, 2, { x: 110, y: 120 }, 0.5)
    expect(c).toEqual({ scale: 2, x: -90, y: -80 })
    expect(zoomed(c, 0.01, { x: 0, y: 0 }, 0.5).scale).toBe(0.5)
    expect(zoomed(c, 100, { x: 0, y: 0 }, 0.5).scale).toBe(2.5)
  })
  it('follows two fingers', () => {
    const c = { scale: 1, x: 0, y: 0 }
    expect(pinched(c, [{ x: 100, y: 100 }, { x: 200, y: 100 }], [{ x: 60, y: 120 }, { x: 260, y: 120 }], 0.5)).toEqual({ scale: 2, x: -140, y: -80 })
    expect(pinched(c, [{ x: 0, y: 0 }, { x: 100, y: 0 }], [{ x: 50, y: 0 }, { x: 51, y: 0 }], 0.5).scale).toBe(0.5)
  })
  it('goes to a site close enough to see its devices', () => {
    const of = { x: 100, y: 200, w: 1000, h: 2000 }
    expect(atLeast({ scale: 0.3, x: 0, y: 0 }, { w: 400 }, of, 0.5)).toEqual({ scale: 0.5, x: -100, y: -88 })
    expect(atLeast({ scale: 0.8, x: 1, y: 2 }, { w: 400 }, of, 0.5)).toEqual({ scale: 0.8, x: 1, y: 2 })
  })
})

it('says which port is down when the other is up', () => {
  const end = (port: string, up: boolean | null) => ({ host_id: 1, port_id: 1, port, description: null, up })
  expect(odd({ state: 'down', a: end('0/49', true), b: end('eth0', false) })).toBe('eth0 is down, 0/49 is up')
  expect(odd({ state: 'down', a: end('0/49', false), b: end('eth0', false) })).toBe('')
  expect(odd({ state: 'up', a: end('0/49', true), b: end('eth0', null) })).toBe('')
})

it('says how much goes through where no speed is known', () => {
  const vlan = link(1, 1, 2, { speed_bps: null, used: null, forward_bps: 69e6, back_bps: 2e6 })
  expect(lineLook([vlan], 'use', NOW)).toEqual({ tone: 'muted', dash: null, words: ['69 Mb/s'] })
})

describe('sites and what is in them', () => {
  const choice = (id: number, name: string, above: string[], sites: number): MapChoice => ({ id, name, above, sites, is_site: sites === 1, devices: 3, down: 0 })
  const all = [choice(1, 'All hosts', [], 3), choice(2, 'North', ['All hosts'], 2), choice(3, 'HQ', ['All hosts', 'North'], 1), choice(4, 'Lab', ['All hosts'], 1)]
  it('leads out to the smallest map that has several', () => {
    expect([1, 2, 3, 4].map((id) => wholeOf(all, all.find((c) => c.id === id)!)?.id)).toEqual([1, 2, 2, 1])
    expect(wholeOf(all.slice(3), all[3]!)).toBeUndefined()
  })
  it('names the sites that a site is linked to, where the reader may know', () => {
    const l = link(9, null, 5)
    l.a.site_id = 7
    expect(endsOf(l)).toEqual([-1007, 5])
    const look = (neighbors: { id: number; name: string }[]) => boxLook(node([-1007]), by(), { addresses: false }, NOW, neighbors).name
    expect([look([{ id: 7, name: 'Annex' }]), look([])]).toEqual(['Annex', 'Another site'])
  })
})

it('a jump of the map begins and ends where it should, and never swings out', () => {
  const [a, b] = [{ scale: 0.5, x: 10, y: 20 }, { scale: 2, x: -300, y: 80 }]
  expect(between(a, b, 0)).toEqual(a)
  expect(between(a, b, 1)).toEqual(b)
  const way = [0, 0.2, 0.4, 0.6, 0.8, 1].map((p) => between(a, b, p).x)
  expect([...way].sort((x, y) => y - x)).toEqual(way)
})
