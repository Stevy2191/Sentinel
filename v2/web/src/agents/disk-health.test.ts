import { expect, test } from 'vitest'
import type { DeviceValue } from '../devices/ports'
import { agoText, disksOf, healthText, healthTone, poweredText } from './disk-health'

const NOW = 10_000
const word = (metric: string, instance: string, text: string, at = NOW) => ({ metric, instance, text, value: null, at }) as DeviceValue
const number = (metric: string, instance: string, value: number) => ({ metric, instance, text: null, value, at: NOW }) as DeviceValue

test('the disks of a server, the worst first', () => {
  const { disks, looked } = disksOf(
    [
      word('disks_looked', '', 'looked'),
      word('disk_power', 'sda', 'awake'),
      word('disk_health', 'sda', 'healthy'),
      number('disk_health_age', 'sda', 600),
      number('disk_temperature', 'sda', 39),
      word('disk_power', 'sdb', 'asleep'),
      word('disk_health', 'sdb', 'healthy'),
      number('disk_health_age', 'sdb', 10_800),
      number('disk_temperature', 'sdb', 39),
      word('disk_power', 'sdc', 'awake'),
      word('disk_health', 'sdc', 'bad sectors, 8 could not be read and 16 were replaced'),
      number('disk_health_age', 'sdc', 660),
      word('disk_power', 'sdd', 'asleep'),
      word('disk_power', 'gone', 'awake', NOW - 5_000),
      word('storage_state', '/', 'x'),
    ],
    NOW + 60,
  )
  expect(disks.map((d) => [d.name, healthText(d), healthTone(d), d.temperature])).toEqual([
    ['sdc', 'Bad sectors', 'warn', null],
    ['sda', 'Healthy', 'ok', 39],
    ['sdb', 'Asleep, healthy 3 h ago', 'none', null],
    ['sdd', 'Asleep, not read yet', 'none', null],
  ])
  expect(disks[0]?.more).toBe('8 could not be read and 16 were replaced')
  expect(looked).toEqual({ ago: 660, failed: null, missing: false })
})

test('why the disks could not be asked', () => {
  expect(disksOf([word('disks_looked', '', 'failed, smartmontools is not installed')], NOW)).toEqual({ disks: [], looked: { ago: null, failed: 'smartmontools is not installed', missing: true } })
  expect(disksOf([], NOW).looked.failed).toBeNull()
})

test('times in words', () => {
  expect([20, 720, 10_800, 400_000].map(agoText)).toEqual(['just now', '12 min ago', '3 h ago', '5 days ago'])
  const day = 86_400
  expect([day, 40 * day, 400 * day, 1522 * day, 731 * day].map(poweredText)).toEqual(['1 day', '40 days', '1 y 1 mo', '4 y 2 mo', '2 y'])
})
