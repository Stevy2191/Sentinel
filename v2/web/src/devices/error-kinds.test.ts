import { expect, it } from 'vitest'
import type { GraphLine } from '../graphs/graphs'
import { errorKinds } from './error-kinds'

it('counts the kinds of errors, the most frequent first', () => {
  const line = (metric: string, ...perSecond: number[]) => ({ metric, points: perSecond.map((v, n) => [n * 300, v]) }) as unknown as GraphLine
  const kinds = errorKinds([line('port.err_crc', 0.01, 0), line('port.err_symbol', 1, 0.5), line('port.err_long', 0, 0), line('port.in', 9)], 300)
  expect(kinds.map((k) => [k.name, k.count])).toEqual([
    ['Symbol errors', 450],
    ['CRC errors', 3],
  ])
  expect(errorKinds([], 300)).toEqual([])
})
