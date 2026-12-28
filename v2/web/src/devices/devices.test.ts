import { describe, expect, it } from 'vitest'
import { bits } from '../status/graph'
import { groupOffers, modelText, offerKey, recommended, sameKey, type DeviceFacts, type Offer } from './devices'
import { busiest, errorsOf, loadOf, portState, realPorts, type Port } from './ports'
import { highest, powerWord } from './values'

const NONE: DeviceFacts = { vendor: null, model: null, os: null, version: null, serial: null, name: null, location: null, contact: null }

const offer = (metric: string, instance: string, recommend: Offer['recommend'] = 'watch'): Offer => ({
  name: `${metric} ${instance}`, params: { part: 'health', metric, instance }, recommend, now: '', state: 'ok', value: 1, unit: '',
})
const answers: Offer = { ...offer('', ''), name: 'SNMP answers', params: { part: 'answers' } }

const port = (part: Partial<Port>): Port => ({
  id: 1, name: '0/1', long_name: '', description: '', kind: 'physical', number: 1, gone: false, mac: null, speed_bps: 1e9, duplex: 'full',
  vlan: null, tagged_vlans: '', admin_status: 'up', down_since: null, oper_status: 'up', bundle: null, role: 'access', role_reason: '', role_set: false, service_id: null, values: {}, poe: null, read_at: null, ...part,
})

it('leaves out bundles that nobody uses', () => {
  const down = { kind: 'bundle', oper_status: 'down' } as const
  const all = [port({ id: 1, bundle: 7 }), port({ id: 7, ...down }), port({ id: 8, ...down }), port({ id: 9, kind: 'bundle' }), port({ id: 10, kind: 'virtual' })]
  expect(realPorts(all).map((p) => p.id)).toEqual([1, 7, 9])
})

it('says what a UPS runs on', () => {
  expect(['On battery', 'On utility power, raised because it is low', 'On bypass, so an outage would not be covered', 'No power comes out'].map(powerWord)).toEqual(['Battery', 'Utility', 'Bypass', 'Off'])
})

it('says a maker once', () => {
  expect(modelText({ ...NONE, vendor: 'Ubiquiti', model: 'ES-48' })).toBe('Ubiquiti ES-48')
  expect(modelText({ ...NONE, vendor: 'Cisco', model: 'Cisco 2911' })).toBe('Cisco 2911')
  expect(modelText(NONE)).toBe('')
})

describe('offers', () => {
  it('are told apart by what they read, whatever else they hold', () => {
    expect(offerKey({ part: 'health', metric: 'cpu_pct', instance: '', levels: { high: 90 } })).toBe(offerKey({ instance: '', metric: 'cpu_pct', part: 'health' }))
    expect(offerKey({ part: 'answers' })).not.toBe(offerKey({ part: 'restart' }))
  })
  it('fold when there are many alike', () => {
    const temps = ['1', '2', '3', '4', '5'].map((n) => offer('temperature', n))
    const groups = groupOffers([answers, ...temps, offer('cpu_pct', '')])
    expect(groups.map((g) => [g.title, g.offers.length, g.fold])).toEqual([['Basics', 1, false], ['Health', 1, false], ['Temperature', 5, true]])
  })
  it('are the same over SNMP and from an agent', () => {
    const disk = (instance: string) => sameKey({ part: 'health', metric: 'storage_pct', instance })
    expect(disk('C:\\ Label:System  Serial Number 1a2b3c4d')).toBe(disk('C:'))
    expect(disk('/srv')).not.toBe(disk('/'))
    expect(sameKey({ part: 'restart' })).toBe(sameKey({ part: 'health', metric: 'uptime', instance: '' }))
  })
  it('are recommended or not', () => {
    expect(recommended([answers, offer('memory_pct', '', 'graph'), offer('storage_pct', '/', 'offer')]).size).toBe(1)
  })
})

describe('ports', () => {
  it('that are turned off are not down', () => {
    expect(portState(port({}))).toBe('up')
    expect(portState(port({ oper_status: 'lower_layer_down' }))).toBe('down')
    expect(portState(port({ admin_status: 'down', oper_status: 'down' }))).toBe('off')
    expect(portState(port({ gone: true }))).toBe('gone')
  })
  it('add up only what is known', () => {
    expect(loadOf(port({}))).toBeNull()
    expect(loadOf(port({ values: { 'port.in_used': 3, 'port.out_used': 7 } }))).toBe(7)
    expect(errorsOf(port({}))).toBeNull()
    expect(errorsOf(port({ values: { 'port.in_errors': 0, 'port.out_discards': 0.5 } }))).toBe(0.5)
  })
  it('are ranked by traffic, VLANs left out', () => {
    const all = [port({ id: 1, values: { 'port.in': 5 } }), port({ id: 2, values: { 'port.in': 1, 'port.out': 9 } }), port({ id: 3, kind: 'virtual', values: { 'port.in': 99 } }), port({ id: 4, values: { 'port.in': 0 } })]
    expect(busiest(all, 5).map((p) => p.id)).toEqual([2, 1])
  })
})

it('counts bits in thousands', () => {
  expect([0, 950, 1000, 1_240_000, 86_400_000, 999_999, 1e10].map(bits)).toEqual(['0 b/s', '950 b/s', '1 kb/s', '1.24 Mb/s', '86.4 Mb/s', '1 Mb/s', '10 Gb/s'])
})

it('finds the hottest sensor', () => {
  const v = (instance: string, value: number | null) => ({ metric: 'temperature', instance, label: '', unit: 'C', value, text: null, low: null, high: null, at: 0 })
  expect(highest([v('1', 30), v('2', 41), v('3', null)], 'temperature')?.instance).toBe('2')
  expect(highest([], 'temperature')).toBeUndefined()
})
