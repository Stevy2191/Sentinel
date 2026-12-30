import { expect, it } from 'vitest'
import { nowRuns, programParams, programRows, toProgram } from './programs'

it('keeps the settings of a check the same when nobody changes them', () => {
  for (const params of [
    { part: 'program', program: 'nginx' },
    { part: 'program', program: 'php-fpm*', count_under: 2, count_over: 50, cpu_over: 80, memory_over: 1536 * 1024 ** 2 },
  ])
    expect(programParams(toProgram(params))).toEqual(params)
  expect(programRows({ part: 'program', program: 'nginx', cpu_over: 80, memory_over: 1024 ** 3 })).toEqual([
    ['Program', 'nginx'],
    ['Warning when together they use more of the CPU than', '80 %'],
    ['Warning when together they use more memory than', '1 GB'],
  ])
})

it('says what runs with a name', () => {
  const all = [
    { name: 'web', count: 1, memory: 1024 ** 2 },
    { name: 'web-2', count: 2, memory: 1024 ** 2 },
    { name: 'systemd-timesyn', count: 1, memory: 0 },
    { name: 'SQLservr.exe', count: 1, memory: 0 },
  ]
  expect(nowRuns(all, 'web')).toBe('Now: it runs, 1 MB of memory')
  expect(nowRuns(all, 'web*')).toBe('Now: 3 run, 2 MB of memory')
  for (const one of ['systemd-timesyncd', 'sqlservr', 'sqlservr.exe', 'w?b']) expect(nowRuns(all, one)).toMatch('it runs')
  for (const none of ['WEB', 'we', 'web-(', '.*']) expect(nowRuns(all, none)).toBe('Nothing with this name runs now.')
})
