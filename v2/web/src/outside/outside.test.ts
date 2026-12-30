import { expect, test } from 'vitest'
import { badgeState, because, byVerdict, countsOf, notListed, partsFor, plain, timeText, withCounts, worstOf, type FoundFeed, type OutsideService, type OwnCheck } from './outside'

const service = (id: number, over: Partial<OutsideService>): OutsideService => ({
  host: { id, name: `s${id}` }, state: 'enabled', affects: '', page: '', follow_route: true, theirs: null, ours: [], verdict: 'fine', others: 3, others_failing: 0, since: null, problems: 0, open: [], day: [], ...over,
})
const check = (state: string | null, now: number | null = null, usual: number | null = null): OwnCheck => ({ service_id: 1, name: 'x', state, state_type: 'hard', output: null, now_ms: now, usual_ms: usual })

test('says what a verdict rests on', () => {
  expect(because(service(1, { verdict: 'fine' }))).toBeNull()
  expect(because(service(1, { verdict: 'us', others_failing: 2 }))).toBe('2 of 3 others fail from here too')
  expect(because(service(1, { verdict: 'us', others: 1, others_failing: 1 }))).toBe('1 of 1 other fails from here too')
  expect(because(service(1, { verdict: 'unclear' }))).toBe('Everything else works from here')
  expect(because(service(1, { verdict: 'unclear', others_failing: 1 }))).toBe('Only 1 of 3 others fails too')
  expect(because(service(1, { verdict: 'unclear', others: 0 }))).toBe('Nothing to compare it with')
})

test('shows the worst first', () => {
  expect(byVerdict([service(1, {}), service(2, { verdict: 'them' }), service(3, { verdict: 'us' })]).map((s) => s.host.id)).toEqual([3, 2, 1])
  expect(worstOf([check('OK'), check('DOWN'), check('WARNING')])?.state).toBe('DOWN')
  expect(worstOf([])).toBeUndefined()
  expect(badgeState('UNREACHABLE')).toBe('unknown')
  expect(badgeState(null)).toBe('pending')
})

test('names what is usual only when it is much slower', () => {
  expect(timeText(check('OK'))).toBeNull()
  expect(timeText(check('OK', 180, 150))).toBe('180 ms')
  expect(timeText(check('OK', 12, 4))).toBe('12 ms')
  expect(timeText(check('OK', 2400, 300))).toBe('2,400 ms (usually 300 ms)')
})

test('takes the state off a vendor’s words', () => {
  expect(plain('WARNING: They report: slow.')).toBe('They report: slow.')
})

const part = (name: string, edition: 'commercial' | 'government' | null = null) => ({ name, state: 'OK', product: false, edition })
const webex: FoundFeed = { url: 'https://status.example.org/index.json', state: 'OK', says: '', parts: [part('Webex Calling', 'commercial'), part('Webex App: Sign in', 'commercial'), part('UCM Cloud', 'government'), part('Hub')], regions: ['EMEA', 'APAC'] }

test('reads what a vendor check counts, and writes it back', () => {
  const params = { url: webex.url, parts: ['webex calling', 'Sign in', 'Fax'], edition: 'commercial', regions: ['emea'] }
  const now = countsOf(params, webex)
  expect(now).toEqual({ parts: ['Webex Calling', 'Sign in', 'Fax'], edition: 'commercial', regions: ['EMEA'] })
  expect(withCounts(params, now)).toEqual({ url: webex.url, parts: now.parts, edition: 'commercial', regions: ['EMEA'] })
  // All of everything is not written down.
  expect(withCounts(params, { parts: [], edition: null, regions: [] })).toEqual({ url: webex.url, parts: [] })
  expect(countsOf({ url: webex.url })).toEqual({ parts: [], edition: null, regions: [] })
  expect(partsFor(webex, 'commercial').map((p) => p.name)).toEqual(['Webex Calling', 'Webex App: Sign in', 'Hub'])
  expect(partsFor(webex, null)).toHaveLength(4)
})

test('knows the parts that a page no longer has', () => {
  // "Sign in" is from before the group was part of the name, and still counts.
  expect(notListed(webex.parts, ['Webex Calling', 'Sign in', 'Fax'])).toEqual(['Fax'])
})
