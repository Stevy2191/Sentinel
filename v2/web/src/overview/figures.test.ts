import { describe, expect, it } from 'vitest'
import { ackText, layer, openText, percent, servicesText, verdict } from './figures'

describe('overview', () => {
  it('says how things are, the worst first', () => {
    expect(verdict({ outside: {}, hosts: {}, services: {} }).text).toBe('Nothing is being watched yet')
    expect(verdict({ outside: {}, hosts: { up: 3 }, services: { ok: 5, pending: 1 } }).text).toBe('Everything is OK')
    expect(verdict({ outside: {}, hosts: { up: 3 }, services: { warning: 1 } }).text).toBe('All hosts are up, 1 service is in trouble')
    expect(verdict({ outside: {}, hosts: { down: 1, unreachable: 2 }, services: { critical: 1, unknown: 3 } }).text).toBe('3 hosts are not up')
    expect(verdict({ outside: {}, hosts: { down: 1 }, services: {} }).text).toBe('1 host is down')
  })

  it('stays calm about planned work', () => {
    expect(verdict({ outside: {}, hosts: { up: 6, ok: 4, downtime: 1 }, services: { ok: 19, downtime: 1 } })).toEqual({ icon: '✓', tone: 'ok', text: 'All good, 1 host in planned downtime' })
    expect(verdict({ outside: {}, hosts: { up: 3, downtime: 1, affected: 2 }, services: { affected: 4 } }).text).toBe('All good, 1 host in planned downtime, 2 more affected by it')
    expect(verdict({ outside: {}, hosts: { up: 3 }, services: { ok: 5, downtime: 2 } }).text).toBe('All good, 2 services in planned downtime')
    expect(verdict({ outside: {}, hosts: { up: 3, downtime: 1, affected: 2 }, services: { critical: 1 } })).toMatchObject({ tone: 'warn', text: '1 service is in trouble, 1 host in planned downtime' })
    expect(verdict({ outside: {}, hosts: { down: 1, downtime: 1 }, services: {} })).toMatchObject({ tone: 'crit', text: '1 host is down' })
  })

  it('tells outside services apart', () => {
    expect(verdict({ outside: { ok: 2 }, hosts: {}, services: {} }).text).toBe('Everything is OK')
    expect(verdict({ outside: { ok: 2, trouble: 1 }, hosts: { up: 3 }, services: { ok: 5 } })).toMatchObject({ tone: 'warn', text: 'Your hosts are fine, 1 outside service is in trouble' })
    expect(verdict({ outside: { trouble: 1, down: 1 }, hosts: { down: 1 }, services: {} }).text).toBe('1 host is down')
  })

  it('says whether problems need someone', () => {
    const text = (open: number, free: number) => {
      const t = openText(open, free)
      return t && `${t.before}${t.strong}${t.after}`
    }
    expect(text(0, 0)).toBeNull()
    expect(text(1, 0)).toBe('1 open problem, acknowledged.')
    expect(text(4, 0)).toBe('4 open problems, all acknowledged.')
    expect(text(4, 2)).toBe('2 problems need someone. 2 more are acknowledged.')
    expect(text(2, 1)).toBe('1 problem needs someone. 1 more is acknowledged.')
    expect(text(1, 1)).toBe('1 problem needs someone.')
  })

  it('names what is in trouble', () => {
    const of = { host: { id: 1, name: 'app-01' }, since: null, critical: 1, warning: 2, unknown: 0, checks: 3, acknowledged: 0 }
    expect(servicesText({ ...of, state: 'critical' })).toBe('1 critical, 2 warning')
    expect(servicesText({ ...of, state: 'down', checks: 1 })).toBe('1 service, because it is down')
    expect(servicesText({ ...of, state: 'unreachable' })).toBe('3 services, because it cannot be reached')
    expect(ackText({ checks: 2, acknowledged: 0 })).toBe('')
    expect(ackText({ checks: 2, acknowledged: 1 })).toBe('1 of 2 acknowledged')
    expect(ackText({ checks: 2, acknowledged: 2 })).toBe('acknowledged')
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
