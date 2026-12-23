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
  it('never tells two states apart by color alone', () => {
    for (const looks of [HOST_STATES, SERVICE_STATES]) {
      const seen = Object.values(looks).map((l) => l.icon + l.word)
      expect(new Set(seen).size).toBe(seen.length)
    }
  })
})
