import { expect, it } from 'vitest'
import { factsOf, nowText, rangeText, type DeviceOffer } from './offers'
import type { DeviceValue } from './ports'

const value = (metric: string, instance = '', more: Partial<DeviceValue> = {}): DeviceValue => ({ metric, instance, label: '', unit: 'C', value: 39.04, text: null, low: 36, high: 41, at: 0, ...more })
const offer = (metric: string, instance = ''): DeviceOffer => ({ kind: 'snmp', metric, instance, name: `${metric} of ${instance}`, status: 'available', service_id: null, gone_at: null, ignored: null })

it('makes one line of a value and what a check of it could be', () => {
  const facts = factsOf([value('temperature', 'Temp 1'), value('port.in', '7'), value('sessions')], [offer('temperature', 'Temp 1'), offer('fan_speed', 'Fan 1')])
  expect(facts.map((f) => [f.name, f.group, !!f.value, !!f.offer])).toEqual([
    ['temperature of Temp 1', 'Environment and parts', true, true],
    ['fan_speed of Fan 1', 'Environment and parts', false, true],
    ['Sessions', 'Other', true, false],
  ])
})

it('tells apart what an agent and SNMP offer', () => {
  const facts = factsOf([value('storage_pct', '/')], [offer('storage_pct', '/'), { ...offer('storage_pct', '/'), kind: 'agent' }])
  expect(new Set(facts.map((f) => f.key)).size).toBe(2)
  expect(facts.every((f) => !!f.value)).toBe(true)
})

it('says how it is', () => {
  expect(nowText(value('temperature'))).toBe('39 °C')
  expect(nowText(value('part_state', '', { value: 1, text: 'OK' }))).toBe('OK')
  expect(nowText(undefined)).toBe('—')
  expect(rangeText(value('temperature'))).toBe('36 °C to 41 °C')
  expect(rangeText(value('temperature', '', { low: 41 }))).toBe('41 °C')
  expect(rangeText(value('part_state', '', { text: 'OK' }))).toBe('—')
})
