import { expect, test } from 'vitest'
import { moments, type RouteChange } from './route'

test('changes of one moment stand together', () => {
  const change = (route: number, step: number): RouteChange => ({ at: route * 600, route, step, before: 'a', before_name: null, now: 'b', now_name: null })
  const all = moments([change(9, 5), change(9, 4), change(3, 2)])
  expect(all.map((m) => [m.route, m.changes.map((c) => c.step)])).toEqual([[9, [4, 5]], [3, [2]]])
  expect(moments([])).toEqual([])
})
