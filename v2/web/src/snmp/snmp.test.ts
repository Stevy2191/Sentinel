import { expect, test } from 'vitest'
import { alertText, isNumber, metricsOf, nowText, openWords, plainName, readBy, type CustomCheck } from './checks'
import { above, contents, encoded, modulesToAsk, oneValue, type SnmpValue } from './mibs'

const check = (some: Partial<CustomCheck>): CustomCheck => ({ oid: '1.0', symbol: 'exValue', name: 'Value', unit: '', scale: null, label: null, states: [], usual: false, thresholds: null, recommend: 'watch', ...some })
const value = (v: string, kind = 'number'): SnmpValue => ({ oid: '1.0', name: 'exValue.0', value: v, unit: '', kind })

test('what a device answers is shown as the check will have it', () => {
  const cool = check({ unit: 'C', scale: 0.1 })
  expect(nowText({ now: [value('271')], rows: 1 }, cool)).toBe('27.1 °C')
  // The MIB says how to show it, so it has its point already.
  expect(nowText({ now: [value('27.1')], rows: 1 }, cool)).toBe('27.1 °C')
  expect(nowText({ now: [value('a', 'text'), value('b', 'text'), value('c', 'text')], rows: 9 }, check({}))).toBe('a, b +7')
  expect(isNumber({ now: [value('1')] }, check({}))).toBe(true)
  expect(isNumber({ now: [value('1')] }, check({ states: [{ value: 1, word: 'on', state: 'ok' }] }))).toBe(false)
  expect(isNumber({ now: [value('a', 'text')] }, check({}))).toBe(false)
})

test('when it alerts is said in words', () => {
  expect(alertText(check({}))).toBeNull()
  expect(alertText(check({ unit: 'C', thresholds: { high: { warning: 30, critical: 35 } } }))).toBe('Warning at 30 °C, critical at 35 °C')
  expect(alertText(check({ usual: true }))).toBe('Warning when it changes')
  const states: CustomCheck['states'] = [
    { value: 1, word: 'ok', state: 'ok' },
    { value: 2, word: 'worn', state: 'warning' },
    { value: 3, word: 'dead', state: 'critical' },
    { value: 4, word: 'gone', state: 'critical' },
    { value: 5, word: 'odd', state: null },
  ]
  expect(alertText(check({ states }))).toBe('Critical when “dead” or “gone”, warning when “worn”')
  expect(openWords(check({ states }))).toEqual(['odd'])
})

test('names and metrics', () => {
  expect(plainName({ name: 'Fan {label} speed' })).toBe('Fan speed')
  const checks = [
    { metric: 'fan', reads: ['1.2', '1.1'] },
    { metric: 'load', reads: ['1.3'] },
    { metric: '', reads: [] },
  ]
  expect([...readBy(checks)]).toEqual(['1.2', '1.3'])
  expect(readBy(undefined).size).toBe(0)
  // The second is only the name of its rows.
  expect([...metricsOf(checks, ['1.1', '1.2'])]).toEqual(['fan'])
})

test('the library and the tree', async () => {
  const m = (name: string, values: number, traps = 0) => ({ name, values, traps, missing: [] })
  const file = { id: 1, file: 'a.mib', modules: [m('Z-MIB', 1), m('Z-TC', 0)], bytes: 1, added_by: 'alex', added_at: 0 }
  expect(modulesToAsk({ files: [file], shipped: [m('UPS-MIB', 9), m('IF-MIB', 9)] })).toEqual(['Z-MIB', 'IF-MIB', 'UPS-MIB'])
  expect(modulesToAsk(undefined)).toEqual([])
  expect(contents({ values: 1214, traps: 1 })).toBe('1,214 values, 1 trap')
  expect(contents({ values: 1, traps: 0 })).toBe('1 value')
  expect(above('1.3.6')).toEqual(['', '1', '1.3'])
  expect(above('')).toEqual([])
  expect(oneValue({ kind: 'value', oid: '1.3', readable: true })).toBe('1.3.0')
  expect(oneValue({ kind: 'column', oid: '1.3', readable: true })).toBeNull()
  expect(await encoded(new File([new Uint8Array(70_000).fill(65)], 'a.mib'))).toEqual({ name: 'a.mib', content: btoa('A'.repeat(70_000)) })
})
