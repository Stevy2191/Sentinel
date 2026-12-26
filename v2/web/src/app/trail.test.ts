import { expect, test } from 'vitest'
import { stepsBack } from './trail'

const back = (...trail: string[]) => stepsBack(trail, trail.length - 1, trail.at(-1) ?? '')

test('Back goes one step, to where the page was opened', () => {
  expect(back('/hosts', '/hosts/1', '/hosts/1/ports/2')).toBe(1)
  expect(back('/hosts', '/hosts/1')).toBe(1)
})

test('to and fro between two pages is not walked again', () => {
  expect(back('/hosts', '/hosts/1', '/hosts/1/ports/2', '/hosts/1')).toBe(3)
  expect(back('/hosts', '/hosts/1', '/hosts/2', '/hosts/1', '/hosts/2')).toBe(3)
  // The same page twice, as after adding a host from it.
  expect(back('/hosts', '/hosts/1', '/hosts/1')).toBe(2)
})

test('it never goes past a page of the menu', () => {
  expect(back('/hosts/1', '/problems', '/hosts/1')).toBe(1)
})

test('nothing before it: 0, and the page it belongs to is next', () => {
  expect(back('/hosts/1')).toBe(0)
  expect(back('/hosts/1', '/hosts/1/ports/2', '/hosts/1')).toBe(0)
})

test('a page nobody noted is one step', () => {
  expect(stepsBack([], 4, '/hosts/1')).toBe(1)
})
