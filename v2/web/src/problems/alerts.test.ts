import { expect, it } from 'vitest'
import { alertLines } from './alerts'

const step = (step: number, due_at: string | null) => ({ step, done_times: due_at ? 0 : 1, due_at })
const action = (steps: ReturnType<typeof step>[]) => ({ action_id: 1, action: 'Tell the team', state: 'running' as const, steps })

const none = { downtime: null, root: null, suppressed_until: null }

it('says who hears of a problem next, or why nobody does', () => {
  expect(alertLines({ pause: 'downtime', escalations: [action([step(1, '2026-12-24T01:00:00Z')])] }, none)).toEqual([{ text: 'None during downtime' }])
  expect(alertLines({ pause: 'held', escalations: [] }, { ...none, root: { id: 1, host: { id: 1, name: 'core-sw-01' } } })).toEqual([{ text: 'None: people hear of its cause' }])
  expect(alertLines({ pause: null, escalations: [] }, none)).toEqual([{ text: 'No action is about it' }])
  expect(alertLines({ pause: null, escalations: [action([step(1, null), step(3, '2026-12-24T02:00:00Z'), step(2, '2026-12-24T01:00:00Z')])] }, none)).toEqual([{ text: 'Tell the team, step 2', next: '2026-12-24T01:00:00Z' }])
  expect(alertLines({ pause: null, escalations: [action([step(1, null)])] }, none)).toEqual([{ text: 'Tell the team: every step is done' }])
})
