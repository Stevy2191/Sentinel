import { expect, test } from 'vitest'
import type { DeviceValue } from '../devices/ports'
import { failedScripts, sayCheck } from './scripts'

const value = (metric: string, instance: string, text: string) => ({ metric, instance, text }) as DeviceValue

test('what a script says is told in words', () => {
  expect(sayCheck(value('script_check', 'Mail', 'warning, 3 waiting, 1 old'))).toBe('Warning: 3 waiting, 1 old')
  expect(sayCheck(value('script_check', 'Mail', 'ok, '))).toBe('OK')
  expect(sayCheck(undefined)).toBe('Not known now')
})

test('scripts that do not work are named', () => {
  const values = [value('script_state', 'a.sh', 'worked, 2 checks'), value('script_state', 'b.sh', 'failed, line 3: no name')]
  expect(failedScripts(values)).toEqual([{ name: 'b.sh', why: 'line 3: no name' }])
})
