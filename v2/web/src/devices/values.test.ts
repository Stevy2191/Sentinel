import { expect, test } from 'vitest'
import type { DeviceValue } from './ports'
import { printerWord, sensorName, suppliesOf } from './values'

const value = (instance: string, value: number | null, more: Partial<DeviceValue> = {}) => ({ metric: 'supply_pct', instance, label: instance, value, text: null, at: 10_000, ...more }) as DeviceValue

test('supplies: the least first, words last, and no cartridge that is gone', () => {
  const values = [value('Drum', 71), value('Waste', null, { text: 'Some left' }), value('Old toner', 2, { at: 5_000 }), value('Black toner', 8), value('CPU', 1, { metric: 'cpu_pct' })]
  expect(suppliesOf(values)).toEqual([
    { name: 'Black toner', left: 8, word: '' },
    { name: 'Drum', left: 71, word: '' },
    { name: 'Waste', left: null, word: 'Some left' },
  ])
})

test('the first complaint of a printer goes on the tile, the others below', () => {
  expect(printerWord('Ready')).toEqual({ word: 'Ready', more: '' })
  expect(printerWord('Paper jam, A door is open')).toEqual({ word: 'Paper jam', more: 'A door is open' })
})

test('a sensor with only a number is called one', () => {
  expect(sensorName('8')).toBe('Sensor 8')
  expect(sensorName('Inlet')).toBe('Inlet')
})
