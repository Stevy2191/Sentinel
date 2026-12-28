import { describe, expect, it } from 'vitest'
import { layer, percent, verdict } from './figures'

describe('overview', () => {
  it('says how things are, the worst first', () => {
    expect(verdict({ outside: {}, hosts: {}, services: {} }).text).toBe('Nothing is being watched yet')
    expect(verdict({ outside: {}, hosts: { up: 3 }, services: { ok: 5, pending: 1 } }).text).toBe('Everything is OK')
    expect(verdict({ outside: {}, hosts: { up: 3 }, services: { warning: 1 } }).text).toBe('All hosts are up, 1 service is in trouble')
    expect(verdict({ outside: {}, hosts: { down: 1, unreachable: 2 }, services: { critical: 1, unknown: 3 } }).text).toBe('3 hosts are not up, 4 services are in trouble')
    expect(verdict({ outside: {}, hosts: { down: 1 }, services: {} }).text).toBe('1 host is not up')
  })

  it('stays calm about planned work', () => {
    expect(verdict({ outside: {}, hosts: { up: 6, ok: 4, downtime: 1 }, services: { ok: 19, downtime: 1 } })).toEqual({ icon: '✓', tone: 'ok', text: 'All good, 1 host in planned downtime' })
    expect(verdict({ outside: {}, hosts: { up: 3, downtime: 1, affected: 2 }, services: { affected: 4 } }).text).toBe('All good, 1 host in planned downtime, 2 more affected by it')
    expect(verdict({ outside: {}, hosts: { up: 3 }, services: { ok: 5, downtime: 2 } }).text).toBe('All good, 2 services in planned downtime')
    expect(verdict({ outside: {}, hosts: { up: 3, downtime: 1, affected: 2 }, services: { critical: 1 } })).toMatchObject({ tone: 'warn', text: '1 service is in trouble, 1 host in planned downtime' })
    expect(verdict({ outside: {}, hosts: { down: 1, downtime: 1 }, services: {} })).toMatchObject({ tone: 'crit', text: '1 host is not up' })
  })

  it('tells outside services apart', () => {
    expect(verdict({ outside: { ok: 2 }, hosts: {}, services: {} }).text).toBe('Everything is OK')
    expect(verdict({ outside: { ok: 2, trouble: 1 }, hosts: { up: 3 }, services: { ok: 5 } })).toMatchObject({ tone: 'warn', text: 'Your hosts are fine, 1 outside service is in trouble' })
    expect(verdict({ outside: { trouble: 1, down: 1 }, hosts: { down: 1 }, services: {} }).text).toBe('1 host is not up, 2 outside services are in trouble')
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
