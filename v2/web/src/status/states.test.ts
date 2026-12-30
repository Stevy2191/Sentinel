import { describe, expect, it } from 'vitest'
import { HOST_STATES, SERVICE_STATES, hostLook } from './states'

const counts = { total: 5, critical: 0, warning: 0, unknown: 0, pending: 0 }

describe('states', () => {
  it('shows the worst service on a host that is up', () => {
    expect(hostLook('up', counts)).toBe(HOST_STATES.up)
    expect(hostLook('up', { ...counts, warning: 2 }).tone).toBe('warn')
    expect(hostLook('up', { ...counts, warning: 2, critical: 1 }).tone).toBe('crit')
    expect(hostLook('down', { ...counts, warning: 2 })).toBe(HOST_STATES.down)
  })
  it('shows how the services are when there is no host check', () => {
    expect(hostLook('none')).toBe(HOST_STATES.none)
    expect(hostLook('none', { ...counts, total: 0 })).toBe(HOST_STATES.none)
    expect(hostLook('none', counts)).toMatchObject({ word: 'OK', tone: 'ok' })
    expect(hostLook('none', { ...counts, pending: 1, warning: 1 }).word).toBe('Warning')
    expect(hostLook('none', { ...counts, pending: 1 }).word).toBe('Pending')
  })
  it('never tells two states apart by color alone', () => {
    for (const looks of [HOST_STATES, SERVICE_STATES]) {
      const seen = Object.values(looks).map((l) => l.icon + l.word)
      expect(new Set(seen).size).toBe(seen.length)
    }
  })
})
