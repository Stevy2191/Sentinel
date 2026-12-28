import { expect, test } from 'vitest'
import type { DeviceValue } from '../devices/ports'
import { clockText, containersOf, fullIn, servicesOf } from './server'

test('when a disk is full', () => {
  const days = (full_in_days: number | null, pace_known = true) => fullIn({ full_in_days, pace_known })
  expect(days(null, false)).toBe('Known after two days')
  expect(days(null)).toBe('Not getting fuller')
  expect(days(0.04)).toBe('About 1 hour')
  expect(days(5.8)).toBe('About 6 days')
  expect(days(240)).toBe('About 8 months')
  expect(days(1e15)).toBe('Over a year')
})

test('how far the clock is off', () => {
  expect(clockText(-0.04)).toBe('On time')
  expect(clockText(1.2)).toBe('1 second ahead')
  expect(clockText(-45)).toBe('45 seconds behind')
  expect(clockText(600)).toBe('10 minutes ahead')
})

test('services, the worst first', () => {
  const value = (instance: string, text: string, at = 10_000, metric = 'service_state') => ({ metric, instance, text, at }) as DeviceValue
  const found = servicesOf([value('cron', 'running'), value('backup', 'failed, exit code 1'), value('atd', 'running'), value('gone', 'failed', 5_000), value('', 'none', 10_000, 'services_trouble')])
  expect(found).toEqual([
    { name: 'backup', state: 'failed', more: 'exit code 1' },
    { name: 'atd', state: 'running', more: '' },
    { name: 'cron', state: 'running', more: '' },
  ])
  expect(servicesOf([])).toEqual([])
})

test('containers, with what each uses', () => {
  const value = (metric: string, instance: string, said: string | number) => ({ metric, instance, text: typeof said === 'string' ? said : null, value: typeof said === 'number' ? said : null, at: 10_000 }) as DeviceValue
  const found = containersOf([
    value('container_state', 'web', 'running'),
    value('container_cpu_pct', 'web', 4),
    value('container_memory', 'web', 3e8),
    value('container_restarts', 'web', 0),
    value('container_state', 'mailer', 'stopped, exit code 1'),
    value('container_memory', 'mailer', 5),
    value('container_restarts', 'mailer', 7),
  ])
  expect(found).toEqual([
    { name: 'mailer', state: 'stopped', more: 'exit code 1', cpu: null, memory: null, restarts: 7 },
    { name: 'web', state: 'running', more: '', cpu: 4, memory: 3e8, restarts: 0 },
  ])
})
