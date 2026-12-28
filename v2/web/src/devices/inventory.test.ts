import { expect, it } from 'vitest'
import { modelOf, versionOf, whatChanged } from './inventory'

it('says what changed', () => {
  expect(whatChanged({ item: 'device', field: 'version' })).toBe('Software version')
  expect(whatChanged({ item: 'Power Supply B', field: '' })).toBe('Power Supply B')
  expect(whatChanged({ item: 'Te1/1/2', field: 'serial' })).toBe('Te1/1/2: serial number')
  expect(whatChanged({ item: 'Slot 1', field: 'asset_tag' })).toBe('Slot 1: asset tag')
})

it('names a part as shortly as it can', () => {
  expect(modelOf({ maker: 'Cisco', model: 'PWR-C1-715WAC', description: 'Supply' })).toBe('Cisco PWR-C1-715WAC')
  expect(modelOf({ maker: 'Cisco', model: 'Cisco Optic', description: null })).toBe('Cisco Optic')
  expect(modelOf({ maker: 'Cisco', model: null, description: 'Fan tray' })).toBe('Fan tray')
  expect(versionOf({ version: '', firmware: null, hardware: 'V02' })).toBe('V02')
})
