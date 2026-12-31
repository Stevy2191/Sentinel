import { expect, it } from 'vitest'
import { opticOf, poeOf, poeShort } from './optic'

it('compares an optic with its own limits', () => {
  const values = { 'port.light_in': -17.3, 'port.light_in_low': -14.4, 'port.light_in_high': 0.5, 'port.light_out': -2.45, 'port.optic_temp': 41.5, 'port.optic_temp_high': 75 }
  expect(opticOf({ values })).toEqual([
    { name: 'Light in', value: '-17.3 dBm', range: 'Fine from -14.4 dBm to 0.5 dBm', beyond: true },
    { name: 'Light out', value: '-2.4 dBm', range: '', beyond: false },
    { name: 'Temperature', value: '41.5 °C', range: 'Fine up to 75 °C', beyond: false },
  ])
  expect(opticOf({ values: { 'port.light_in': -40 } })[0]?.value).toBe('None')
  // The device names no limit.
  expect(opticOf({ values: { 'port.light_in': -18.7, 'port.light_in_needs': -14.4 } })[0]).toMatchObject({ range: 'Its type needs -14.4 dBm or more', beyond: true })
  expect(opticOf({ values: { 'port.in': 5 } })).toEqual([])
})

it('says how much power a port gives', () => {
  expect(poeOf({ poe: 'on', values: { 'port.poe_power': 6.4 } })).toBe('On, 6.4 W')
  expect(poeOf({ poe: 'on', values: {} })).toBe('On')
  expect(poeOf({ poe: null, values: {} })).toBeNull()
  expect(poeShort({ poe: 'waiting', values: { 'port.poe_power': 0 } })).toBe('—')
  expect(poeShort({ poe: 'fault', values: {} })).toBe('Fault')
})
