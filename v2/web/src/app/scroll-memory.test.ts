import { expect, test } from 'vitest'
import { atPath, pathOf } from './scroll-memory'

interface Box {
  parentElement: Box | null
  children: Box[]
}
const box = (...children: Box[]): Box => {
  const b: Box = { parentElement: null, children }
  for (const c of children) c.parentElement = b
  return b
}

test('a box is found again by its place in the page', () => {
  const list = box()
  const page = box(box(), box(box(), list)) as unknown as Element
  const path = pathOf(list as unknown as Element, page)
  expect(path).toBe('1/1')
  expect(atPath('1/1', page)).toBe(list)
  expect(pathOf(page, page)).toBe('')
  expect(atPath('', page)).toBe(page)
  // Not drawn yet, or not in the page at all.
  expect(atPath('1/7/2', page)).toBeUndefined()
  expect(pathOf(box() as unknown as Element, page)).toBeNull()
})
