import { expect, it } from 'vitest'
import { csvTable } from '../graphs/csv'
import { addLink, bundleSpeed, byPort, whatIs, type Neighbor } from './neighbors'

const near = (more: Partial<Neighbor> = {}): Neighbor => ({ port: { id: 1, name: '0/1' }, name: 'ap-hq-12', host: null, in_sentinel: false, its_port_id: null, its_port: 'eth0', kind: 'access_point', description: '', model: null, address: '10.20.30.12', told_by: ['lldp'], last_seen: 0, gone: false, ...more })

it('offers to add what nobody watches yet', () => {
  expect(addLink(near(), 7, 3)).toBe('/config/hosts/new?what=network&folder=7&address=10.20.30.12&name=ap-hq-12&back=%2Fhosts%2F3%3Ftab%3Dneighbors')
  expect(addLink(near({ kind: 'server' }), 7, 3)).toContain('what=device')
  for (const not of [{ in_sentinel: true }, { gone: true }, { kind: 'phone' as const }, { address: null }]) expect(addLink(near(not), 7, 3)).toBeNull()
})

it('knows what is on a port now', () => {
  const on = byPort([near(), near({ name: 'pc' }), near({ name: 'old', gone: true }), near({ port: null })])
  expect(on.get(1)?.map((n) => n.name)).toEqual(['ap-hq-12', 'pc'])
  expect(on.size).toBe(1)
})

it('says what it is', () => {
  expect(whatIs(near())).toBe('Access point')
  expect(whatIs(near({ description: 'UniFi access point' }))).toBe('UniFi access point')
  // The long story of its software stays out of the list.
  const long = 'UDM-SE, 4.4.6.12345, Linux 5.4.196-ui-example #1 SMP Mon Jan 5 2026'
  expect(whatIs(near({ description: long }))).toBe('UDM-SE')
  expect(whatIs(near({ description: long, model: 'UniFi Dream Machine SE' }))).toBe('UniFi Dream Machine SE')
  expect(whatIs(near({ description: 'Example Operating System Software for modular chassis release 4', kind: 'switch' }))).toBe('Switch')
  expect(whatIs(near({ description: 'Example Operating System Software for modular chassis release 4', kind: 'other' }))).toMatch(/^Example Operating.{1,30}…$/)
})

it('says how much of a bundle is there', () => {
  expect(bundleSpeed({ speed_bps: 2e10, full_speed_bps: 2e10 })).toBe('20 Gb/s')
  expect(bundleSpeed({ speed_bps: 1e9, full_speed_bps: 2e9 })).toBe('1 of 2 Gb/s')
  expect(bundleSpeed({ speed_bps: 1e8, full_speed_bps: 1.1e9 })).toBe('100 Mb/s of 1.1 Gb/s')
  expect(bundleSpeed({ speed_bps: 0, full_speed_bps: 2e9 })).toBe('0 of 2 Gb/s')
  expect(bundleSpeed({ speed_bps: 0, full_speed_bps: 0 })).toBe('—')
})

it('keeps a name that looks like a formula as text', () => expect(csvTable([['=1+1', 'a"b']])).toBe('"\'=1+1","a""b"\r\n'))
