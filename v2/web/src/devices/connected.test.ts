import { expect, it } from 'vitest'
import { addStationLink, finds, nameOf, onEachPort, wayTo, type Station } from './connected'

const station = (more: Partial<Station> = {}): Station => ({
  mac: '02:00:00:aa:0b:1c', maker: 'Example', made_up: false, host: null, also: [], in_sentinel: false, says: null,
  addresses: [{ address: '10.20.30.40', dns: 'cam-07.example.org', netbios: 'CAM-07' }],
  port: { id: 7, name: '0/7' }, vlan: 30, how: 'port', via: null, since: 0, seen: 0, ...more,
})

it('names it by what is known best', () => {
  expect(nameOf(station({ host: { id: 1, name: 'cam-lobby' } }))).toBe('cam-lobby')
  expect(nameOf(station({ says: 'cam-lobby-7' }))).toBe('cam-lobby-7')
  expect(nameOf(station())).toBe('cam-07.example.org')
  expect(nameOf(station({ addresses: [{ address: '10.20.30.40', dns: null, netbios: 'CAM-07' }] }))).toBe('CAM-07')
  expect(nameOf(station({ addresses: [] }))).toBeNull()
})

it('says how it is reached without guessing', () => {
  expect(onEachPort([station(), station(), station({ via: 'ap-hq-12' }), station({ port: null })])).toEqual(new Map([[7, 2]]))
  expect(wayTo(station(), 1)).toBe('')
  expect(wayTo(station(), 3)).toBe('1 of 3 on this port')
  expect(wayTo(station({ how: 'access_point', via: 'ap-hq-12' }), 9)).toBe('Through ap-hq-12')
  expect(wayTo(station({ how: 'switch' }), 15)).toBe('1 of 15 on this port')
  expect(wayTo(station({ how: 'arp' }), 5)).toBe('Not seen by a switch')
})

it('finds a MAC address in any way of writing it', () => {
  for (const typed of ['', '0/7', 'cam-07', '30.40', 'example', '02:00:00:AA', '0200.00aa.0b1c', '00-AA-0B', '0b1c']) expect(finds(station(), typed), typed).toBe(true)
  expect(finds(station({ host: { id: 1, name: 'app-01' }, also: [{ id: 2, name: 'app-01 website' }] }), 'website')).toBe(true)
  for (const typed of ['printer', 'beef', '1c0b']) expect(finds(station(), typed), typed).toBe(false)
})

it('offers to watch what has an address and is not watched', () => {
  expect(addStationLink(station(), 7, 3)).toBe('/config/hosts/new?what=device&folder=7&address=10.20.30.40&name=cam-07.example.org&back=%2Fhosts%2F3%3Ftab%3Dneighbors%26show%3Dall')
  expect(addStationLink(station({ in_sentinel: true }), 7, 3)).toBeNull()
  expect(addStationLink(station({ addresses: [] }), 7, 3)).toBeNull()
})
