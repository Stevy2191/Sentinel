import { expect, it } from 'vitest'
import { steps } from './steps'

const done = (f: Parameters<typeof steps>[0]) => steps(f).map((s) => s.done)

it('does not count what is there from the start', () => {
  expect(done({ hosts: ['sentinel'], folders: 1, users: 1, alerts: false })).toEqual([false, false, false, false])
  expect(done({ hosts: ['core-sw-01', 'sentinel'], folders: 2, users: 2, alerts: true })).toEqual([true, true, true, true])
})

it('leaves out what someone may not do', () => {
  expect(done({ hosts: [], folders: 1, users: null, alerts: null })).toEqual([false, false])
})
