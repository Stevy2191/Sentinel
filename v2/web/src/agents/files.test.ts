import { expect, it } from 'vitest'
import { fileRows, foundText, toDraft, toParams, type Found } from './files'

it('keeps the settings of a check the same when nobody changes them', () => {
  for (const params of [
    { part: 'file', path: '/srv/*.dump' },
    { part: 'file', path: 'D:\\Backup', older_than: 93_600, smaller_than: 500 * 1024 ** 2, total_over: 1536 * 1024 ** 3, count_over: 0 },
    // Not a whole number of any unit.
    { part: 'file', path: '/a', older_than: 90, smaller_than: 1500 },
  ])
    expect(toParams(toDraft(params))).toEqual(params)
})

it('shows a level in the largest unit that fits', () => {
  const { levels } = toDraft({ path: '/a', older_than: 172_800, smaller_than: 1024 })
  expect(levels.older_than).toEqual({ on: true, text: '2', unit: 'days' })
  expect(levels.smaller_than).toEqual({ on: true, text: '1', unit: 'KB' })
  expect(levels.count_over.on).toBe(false)
})

it('sends what is no number as typed', () => {
  const draft = toDraft({ path: ' /a ' })
  draft.levels.older_than = { on: true, text: 'soon', unit: 'hours' }
  draft.levels.total_over = { on: true, text: '1.5', unit: 'KB' }
  expect(toParams(draft)).toEqual({ part: 'file', path: '/a', older_than: 'soon', total_over: 1536 })
})

it('says what was found', () => {
  const found: Found = { state: 'there', files: 0, bytes: 0, more: false, newest: null }
  expect(foundText(found)).toBe('No files')
  expect(foundText({ ...found, files: 1 })).toBe('1 file')
  expect(foundText({ ...found, files: 100_000, more: true })).toBe('At least 100,000 files')
  expect(fileRows({ part: 'file', path: '/a', older_than: 93_600, count_over: 1000 })).toEqual([
    ['Path', '/a'],
    ['Warning when the newest file is older than', '1 day 2 h'],
    ['Warning when it holds more files than', '1,000'],
  ])
})
