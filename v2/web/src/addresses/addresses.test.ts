import { expect, it } from 'vitest'
import { cellsOf, fitting, networkOf, numberOf, percent, rangeOf, requestOf, slugOf, textOf, type Address, type Subnet } from './addresses'

const subnet = (network: string, more: Partial<Subnet> = {}): Subnet => ({ network, name: '', named: false, vlan: null, vlan_from: null, folder_id: null, folder: null, folder_set: false, routers: [], size: 254, used: 0, today: 0, dhcp: null, twice: 0, dns: 0, hidden: false, written: false, ...more })

it('counts with addresses', () => {
  expect(numberOf('10.20.50.7')).toBe(169_095_687)
  expect(textOf(169_095_687)).toBe('10.20.50.7')
  expect(textOf(numberOf('255.255.255.255') ?? 0)).toBe('255.255.255.255')
  expect([numberOf('10.20.50'), numberOf('10.20.50.256'), numberOf('a.b.c.d')]).toEqual([null, null, null])
  expect(rangeOf('10.20.52.0/23').map(textOf)).toEqual(['10.20.52.0', '10.20.53.255'])
  expect(slugOf('10.20.52.0/23')).toBe('10-20-52-0-23')
  expect(networkOf(slugOf('10.20.52.0/23'))).toBe('10.20.52.0/23')
})

it('finds subnets', () => {
  const all = [subnet('10.20.0.0/16', { name: 'Everything' }), subnet('10.20.50.0/24', { name: 'Office', vlan: 50, folder: 'HQ' }), subnet('10.20.52.0/23', { name: 'Phones', vlan: 52, routers: [{ host: { id: 1, name: 'fw-hq-01' }, port: 'Vlan52', address: '10.20.52.1' }] })]
  const of = (text: string) => fitting(all, text).map((s) => s.name)
  expect(of('10.20.53.9')).toEqual(['Everything', 'Phones'])
  expect(of('50')).toEqual(['Office'])
  expect(of('vlan 52')).toEqual(['Phones'])
  expect(of('hq')).toEqual(['Office', 'Phones'])
  expect(of('10.20.5')).toEqual(['Office', 'Phones'])
  expect(of(' ')).toHaveLength(3)
  expect(of('nothing')).toEqual([])
})

it('lays out the addresses', () => {
  const found: Address = { address: '10.20.50.7', seen: 1, today: true, devices: [], twice: false, dns: null }
  const cells = cellsOf('10.20.50.0/24', '10.20.50.0', [found])
  expect(cells).toHaveLength(256)
  expect(cells.filter((c) => c.none).map((c) => c.label)).toEqual(['0', '255'])
  expect(cells[7]?.found).toBe(found)
  // The second half of a /23: .0 is an address like any other.
  const half = cellsOf('10.20.52.0/23', '10.20.53.0', [])
  expect(half.filter((c) => c.none).map((c) => c.address)).toEqual(['10.20.53.255'])
  expect(cellsOf('10.20.9.8/29', '10.20.9.8', []).map((c) => c.label)).toEqual(['8', '9', '10', '11', '12', '13', '14', '15'])
})

it('keeps apart what a person wrote and what was found', () => {
  const s = subnet('10.20.50.0/24', { name: 'Vlan50', vlan: 50, vlan_from: 'port', folder_id: 3, folder: 'HQ' })
  expect(requestOf(s)).toMatchObject({ name: '', vlan: null, folder_id: null })
  expect(requestOf({ ...s, named: true, vlan_from: 'person', folder_set: true })).toMatchObject({ name: 'Vlan50', vlan: 50, folder_id: 3 })
})

it('writes shares', () => {
  expect([percent(0, 254), percent(1, 254), percent(127, 254), percent(1, 0)]).toEqual(['0%', '<1%', '50%', '—'])
})
