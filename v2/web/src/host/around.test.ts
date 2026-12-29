import { describe, expect, it } from 'vitest'
import { NO_CHOICE, candidates, choose, goesBehind, setFirst, sideOf, toSend, toggleAdd, waiting, type Near } from './around'

const near = (host_id: number | null, name: string, side: Near['side'], more: Partial<Near> = {}): Near => ({ host_id, name, kind: 'switch', address: null, ports: [], side, set: false, ...more })

const core = near(1, 'core-sw-01', null)
const other = near(2, 'access-sw-02', null)
const ap = near(3, 'ap-lobby', 'behind', { kind: 'access_point' })
const newAp = near(null, 'ap-office-1', 'behind', { kind: 'access_point', address: '10.20.7.13' })
const newSwitch = near(null, 'sw-9', null, { address: '10.20.0.9' })
const all = [core, other, ap, newAp, newSwitch]

describe('how a device is connected', () => {
  it('leaves what nobody can tell alone', () => {
    expect(toSend(all, NO_CHOICE)).toEqual({ body: { first: false, near: [{ host_id: 3, side: 'behind' }] }, count: 1 })
  })

  it('puts the rest behind it once it is known what it is reached through', () => {
    const c = choose(NO_CHOICE, core, 'through')
    expect(all.map((n) => sideOf(n, c))).toEqual(['through', 'behind', 'behind', 'behind', 'behind'])
    expect(toSend(all, choose(c, other, 'neither')).count).toBe(2)
  })

  it('has nothing in front of the first device', () => {
    const c = setFirst(choose(choose(NO_CHOICE, core, 'through'), ap, 'neither'), true)
    expect(toSend(all, c).body).toEqual({
      first: true,
      near: [
        { host_id: 1, side: 'behind' },
        { host_id: 2, side: 'behind' },
        { host_id: 3, side: 'neither' },
      ],
    })
    expect(choose(c, core, 'through').first).toBe(false)
  })

  it('adds those that are not in Sentinel, and knows which are behind it', () => {
    const c = toggleAdd(toggleAdd(NO_CHOICE, newAp), newSwitch)
    expect(candidates(all, c)).toEqual([
      { key: '10.20.7.13', name: 'ap-office-1', address: '10.20.7.13', kind: 'network' },
      { key: '10.20.0.9', name: 'sw-9', address: '10.20.0.9', kind: 'network' },
    ])
    expect([goesBehind(newAp, c), goesBehind(newSwitch, c), goesBehind(newSwitch, setFirst(c, true))]).toEqual([true, false, true])
    expect(toggleAdd(c, newAp).add).toHaveLength(1)
  })

  it('counts what waits for a person', () => {
    expect(waiting({ first: false, near: [...all, near(5, 'x', 'neither'), near(6, 'y', 'through', { set: true })] })).toBe(3)
    expect(waiting(undefined)).toBe(0)
  })
})
