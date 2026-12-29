import { expect, test } from 'vitest'
import { PAGES } from '../app/pages'
import { dayLine, homeLine, konami, PAGE_LINES, pageLine, searchLine, uptimeLine } from './fun'

const MONDAY = new Date(2027, 0, 11)

test('page lines are for real pages, and never for problems or the audit log', () => {
  const paths = PAGES.map((p) => p.path)
  for (const path of Object.keys(PAGE_LINES)) expect(paths).toContain(path)
  for (const path of ['/problems', '/problems/:id', '/admin/audit', undefined]) expect(pageLine(path, MONDAY, () => 0)).toBeUndefined()
})

test('a page line comes on some visits, and special days have their own', () => {
  expect(pageLine('/hosts', MONDAY, () => 0.9)).toBeUndefined()
  expect(pageLine('/hosts', MONDAY, () => 0)).toBe(PAGE_LINES['/hosts']?.[0])
  expect(pageLine('/hosts', new Date(2027, 11, 25), () => 0)).toContain('Christmas')
})

test('knows the days', () => {
  expect(dayLine(MONDAY)).toBeUndefined()
  expect(dayLine(new Date(2027, 6, 30))).toContain('SysAdmin')
  expect(dayLine(new Date(2027, 6, 23))).toContain('read-only')
  expect(dayLine(new Date(2027, 7, 13))).toContain('13th')
})

test('answers only the exact words', () => {
  expect(searchLine(' It’s  always DNS')).toContain('It was DNS')
  expect(searchLine('coffee machine')).toBeUndefined()
  expect(searchLine('constructor')).toBeUndefined()
  expect(homeLine('127.0.0.1')).toBe("There's no place like 127.0.0.1.")
  expect(homeLine('10.20.1.1')).toBeUndefined()
  expect([364, 365, 1000].map(uptimeLine)).toEqual([undefined, expect.stringContaining('dares'), expect.stringContaining('faithful')])
})

test('the code works after a wrong start, once', () => {
  const typed = konami()
  const code = ['ArrowUp', 'ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'ArrowLeft', 'ArrowRight', 'B', 'a']
  expect(code.map(typed)).toEqual([...Array<boolean>(10).fill(false), true])
  expect(typed('a')).toBe(false)
})
