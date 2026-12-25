import { expect, it } from 'vitest'
import { xTicks, yTicks } from './scale'

it('picks round steps that hold the highest value', () => {
  expect(yTicks(0.9, 2.3)).toEqual([0, 1, 2, 3])
  expect(yTicks(0, 100)).toEqual([0, 50, 100])
  expect(yTicks(0, 0.9)).toEqual([0, 0.5, 1])
  expect(yTicks(-12, 30)).toEqual([-20, 0, 20, 40])
  expect(yTicks(0, 0)).toEqual([0, 1])
  expect(yTicks(36, 41, 4, true)).toEqual([36, 38, 40, 42])
  expect(yTicks(5, 5, 4, true)).toEqual([0, 2, 4, 6])
})

it('spreads moments evenly', () => {
  expect(xTicks(0, 100, 5)).toEqual([0, 25, 50, 75, 100])
})
