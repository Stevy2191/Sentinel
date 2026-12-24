import { describe, expect, it } from 'vitest'
import { layer, percent, verdict } from './figures'

describe('overview', () => {
  it('says how things are, the worst first', () => {
    expect(verdict({ hosts: {}, services: {} }).text).toBe('Nothing is being watched yet')
    expect(verdict({ hosts: { up: 3 }, services: { ok: 5, pending: 1 } }).text).toBe('Everything is OK')
    expect(verdict({ hosts: { up: 3 }, services: { warning: 1 } }).text).toBe('All hosts are up, 1 service is in trouble')
    expect(verdict({ hosts: { down: 1, unreachable: 2 }, services: { critical: 1, unknown: 3 } }).text).toBe('3 hosts are not up, 4 services are in trouble')
    expect(verdict({ hosts: { down: 1 }, services: {} }).text).toBe('1 host is not up')
  })

  it('adds up a layer', () => {
    expect(layer({ at: '', alerts: 0, problems: { disaster: 1, high: 2, warning: 4 } }, ['disaster', 'high'])).toBe(3)
  })

  it('never rounds up to 100', () => {
    expect(percent(100)).toBe('100%')
    expect(percent(99.996)).toBe('99.99%')
    expect(percent(97.1)).toBe('97.1%')
  })
})
