import { expect, it } from 'vitest'
import { shortened, toChanges, type ServerSetting } from './form'

const setting = (key: string, value: ServerSetting['value'], more: Partial<ServerSetting> = {}): ServerSetting => ({ key, value, default: null, secret: false, set: true, editable: true, min: null, max: null, ...more })
const SETTINGS = [
  setting('general.server_name', '2024'),
  setting('smtp.port', 587, { min: 1, max: 65535 }),
  setting('smtp.password', null, { secret: true }),
  setting('look.fun', true),
  setting('retention.metrics_raw_days', 30, { min: 3, max: 3650 }),
]

it('sends only what changed, numbers as numbers and text as text', () => {
  expect(toChanges(SETTINGS, { 'general.server_name': '2025', 'smtp.port': '587', 'smtp.password': '', 'look.fun': false, 'retention.metrics_raw_days': '14' })).toEqual({
    'general.server_name': '2025',
    'look.fun': false,
    'retention.metrics_raw_days': 14,
  })
  expect(toChanges(SETTINGS, { 'general.server_name': '', 'smtp.port': 'x', 'smtp.password': 'secret' })).toEqual({ 'general.server_name': null, 'smtp.port': 'x', 'smtp.password': 'secret' })
})

it('notices when data would be deleted', () => {
  expect(shortened(SETTINGS, { 'retention.metrics_raw_days': '14' })).toEqual(['retention.metrics_raw_days'])
  expect(shortened(SETTINGS, { 'retention.metrics_raw_days': '300', 'smtp.port': '25' })).toEqual([])
  expect(shortened(SETTINGS, { 'retention.metrics_raw_days': '' })).toEqual([])
})
