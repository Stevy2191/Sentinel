import { expect, test } from 'vitest'
import { circuitDraft, circuitInput, contactText, type Circuit } from './circuits'

const line: Circuit = { id: 1, name: 'Fiber', provider: 'Provider A', reference: '', phone: '555-0100', used_for: 'backup', state: 'up', port: { id: 7, name: 'wan1', host_id: 3, host_name: 'fw-hq-01' }, leads_to: null, port_hidden: false, down_bps: 1_000_000_000, up_bps: 35_500_000, speed_bps: 1_000_000_000, in_bps: null, out_bps: null, load_pct: null, notes: '' }

test('a circuit stays the same through the form', () => {
  expect(circuitDraft(line)).toMatchObject({ host: '3', port: '7', down: '1000', up: '35.5' })
  expect(circuitInput(circuitDraft(line))).toEqual({ name: 'Fiber', provider: 'Provider A', reference: '', phone: '555-0100', used_for: 'backup', port_id: 7, leads_to: null, down_bps: 1_000_000_000, up_bps: 35_500_000, notes: '' })
})

test('speeds as people type them', () => {
  const of = (down: string) => circuitInput({ ...circuitDraft(), down }).down_bps
  expect(of('')).toBeNull()
  expect(of('1,000')).toBe(1_000_000_000)
  expect(of('fast')).toBe(0)
})

test('who to call', () => expect(contactText(line)).toBe('Provider A · 555-0100'))
