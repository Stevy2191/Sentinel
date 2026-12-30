import { expect, it } from 'vitest'
import { fromStored, toStored } from './prefs'

const SERVER = { name: 'Sentinel', theme: 'dark' as const, fun: true, eye: true }
const NONE = { theme: null, time_zone: null, start_page: null, fun: null, closed_groups: null, getting_started: null, overview_page: null }

it('fills in defaults', () => {
  expect(fromStored(NONE, SERVER)).toEqual({ theme: 'dark', timeZone: null, startPage: null, fun: true, closedGroups: [], gettingStarted: true, overviewPage: null })
})

it('sends only what changed, and defaults as "not picked"', () => {
  expect(toStored({ fun: false, gettingStarted: false })).toEqual({ fun: false, getting_started: false })
  expect(toStored({ fun: true, startPage: null, closedGroups: [], timeZone: null })).toEqual({ fun: true, start_page: null, closed_groups: null, time_zone: null })
  expect(fromStored({ ...NONE, ...toStored({ startPage: '/hosts', closedGroups: ['Admin'] }) }, SERVER)).toMatchObject({ startPage: '/hosts', closedGroups: ['Admin'] })
})

it('takes the look the administrator chose until people pick their own', () => {
  const light = { name: 'HQ', theme: 'light' as const, fun: false, eye: true }
  expect(fromStored(NONE, light)).toMatchObject({ theme: 'light', fun: false })
  expect(fromStored({ ...NONE, theme: 'dark', ...toStored({ fun: true }) }, light)).toMatchObject({ theme: 'dark', fun: true })
})
