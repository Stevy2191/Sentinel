import { expect, it, vi } from 'vitest'
import { fromStored, toStored } from './prefs'

vi.stubGlobal('localStorage', { getItem: () => null })
const NONE = { theme: null, time_zone: null, start_page: null, fun: null, closed_groups: null, getting_started: null }

it('fills in defaults', () => {
  expect(fromStored(NONE)).toEqual({ theme: 'dark', timeZone: null, startPage: '/', fun: true, closedGroups: [], gettingStarted: true })
})

it('sends only what changed, and defaults as "not picked"', () => {
  expect(toStored({ fun: false, gettingStarted: false })).toEqual({ fun: false, getting_started: false })
  expect(toStored({ fun: true, startPage: '/', closedGroups: [], timeZone: null })).toEqual({ fun: null, start_page: null, closed_groups: null, time_zone: null })
  expect(fromStored({ ...NONE, ...toStored({ startPage: '/hosts', closedGroups: ['Admin'] }) })).toMatchObject({ startPage: '/hosts', closedGroups: ['Admin'] })
})
