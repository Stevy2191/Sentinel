import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { paced, retryDelay } from './live'

describe('live updates', () => {
  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => void vi.useRealTimers())

  it('gathers a storm of changes into few loads', async () => {
    const job = vi.fn(() => Promise.resolve())
    const p = paced(job, 2000)
    for (let i = 0; i < 50; i++) p.run()
    expect(job).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(2000)
    expect(job).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(10_000)
    expect(job).toHaveBeenCalledTimes(2)
  })
  it('loads once more when something changed during a slow load, even a failed one', async () => {
    let fail = () => {}
    const job = vi.fn(() => new Promise<void>((_, reject) => (fail = () => reject(new Error('down')))))
    const p = paced(job, 2000)
    p.run()
    await vi.advanceTimersByTimeAsync(30_000)
    p.run()
    expect(job).toHaveBeenCalledTimes(1)
    fail()
    await vi.advanceTimersByTimeAsync(2000)
    expect(job).toHaveBeenCalledTimes(2)
    p.stop()
  })
  it('waits longer each time, up to a minute', () => {
    expect([0, 1, 2, 9].map((n) => retryDelay(n, 1))).toEqual([2000, 4000, 8000, 60_000])
    expect(retryDelay(0, 0)).toBe(1000)
  })
})
