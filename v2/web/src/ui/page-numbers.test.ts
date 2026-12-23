import { expect, test } from 'vitest'
import { pageNumbers } from './page-numbers'

test('offers the first, the last and the pages around this one', () => {
  expect(pageNumbers(1, 1)).toEqual([1])
  expect(pageNumbers(2, 3)).toEqual([1, 2, 3])
  expect(pageNumbers(1, 20)).toEqual([1, 2, 0, 20])
  expect(pageNumbers(10, 20)).toEqual([1, 0, 9, 10, 11, 0, 20])
  expect(pageNumbers(20, 20)).toEqual([1, 0, 19, 20])
})

test('shows a number instead of a gap of one page', () => {
  expect(pageNumbers(4, 7)).toEqual([1, 2, 3, 4, 5, 6, 7])
})
