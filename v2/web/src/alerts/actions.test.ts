import { describe, expect, it } from 'vitest'
import { aboutText, newAction, newStep, span, stepsText, ticketStep, type Names } from './actions'

const n: Names = {
  folder: (id) => ({ 2: 'HQ', 3: 'Annex', 4: 'Data center' })[id],
  host_group: () => undefined,
  tag: () => 'Category: Network',
  time_period: () => 'After hours',
  on_call: () => 'On call: Network',
  group: () => 'Network team',
  user: () => 'Alex Morgan',
  channel: () => 'IT space',
}

describe('an action in words', () => {
  it('says which problems', () => {
    const a = newAction()
    expect(aboutText(a, n)).toBe('High and up')
    expect(aboutText({ ...a, conditions: [] }, n)).toBe('Every problem')
    const conditions = [...a.conditions, { kind: 'folder' as const, ids: [2, 3, 4], not: true }, { kind: 'host_group' as const, ids: [1] }]
    expect(aboutText({ ...a, conditions }, n)).toBe('High and up · not HQ, Annex and 1 more · 1 host group')
    expect(aboutText({ ...a, conditions, combine: 'any' }, n)).toBe('High and up or not HQ, Annex and 1 more or 1 host group')
    expect(aboutText({ ...a, conditions, combine: 'A and (B or C)' }, n)).toContain('(A and (B or C))')
  })
  it('says who is told when', () => {
    const steps = [{ ...newStep(60), to: [{ kind: 'user' as const, id: 1 }], repeat_minutes: 120, repeat_times: 3 }, { ...newStep(), to: [{ kind: 'group' as const, id: 1 }], repeat_minutes: 30 }]
    expect(stepsText({ ...newAction(), steps }, n)).toBe('Network team at once, every 30 min; Alex Morgan after 1 h, every 2 h (3×)')
    expect(stepsText({ ...newAction(), steps: [ticketStep(), ticketStep(15)] }, n)).toBe('A ticket at once; a ticket after 15 min')
    expect([span(45), span(1440), span(90)]).toEqual(['45 min', '1 d', '90 min'])
  })
})
