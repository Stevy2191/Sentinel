import { expect, test } from 'vitest'
import { changesUrl, issueUrl } from './about'

const build = { commit: '6b89358aa', at: '2026-12-28T17:30:26Z' }

test('a new issue says which build it is about', () => {
  const body = (about: Parameters<typeof issueUrl>[0]) => new URL(issueUrl(about)).searchParams.get('body')
  expect(body({ version: '2.0.0', build })).toContain('Sentinel 2.0.0, build 6b89358 of 2026-12-28\n')
  expect(body({ version: '2.0.0', build: null })).toContain('Sentinel 2.0.0, own build\n')
})

test('the changes lie between two builds', () => {
  expect(changesUrl(build, { ...build, commit: 'ff' })).toBe('https://github.com/Stevy2191/Sentinel/compare/6b89358aa...ff')
})
