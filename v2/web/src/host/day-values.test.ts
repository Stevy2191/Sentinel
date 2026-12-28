import { expect, it } from 'vitest'
import type { GraphValue } from '../graphs/graphs'
import { dayValues } from './day-values'

const v = (metric: string, more: Partial<GraphValue> = {}): GraphValue => ({ id: 0, host_id: 1, host: 'h', service: '', device: false, metric, instance: '', unit: 'ms', ...more })
const names = (all: GraphValue[]) => all.map((x) => [x.service, x.metric].filter(Boolean).join(' '))

it('shows what says most about each kind of host', () => {
  const answers = [v('loss', { unit: '%' }), v('rtt_avg')]
  const ups = ['output_voltage', 'input_voltage', 'ups_load', 'battery_charge'].map((m) => v(m, { device: true }))
  expect(names(dayValues('ups', [...ups, ...answers]))).toEqual(['battery_charge', 'ups_load', 'input_voltage', 'rtt_avg'])
  // Not read over SNMP: its answers and its checks, each measurement once.
  const checks = [v('rtt_avg', { service: 'Ping' }), v('connect_time', { service: 'SQL' }), v('free', { service: 'Disk', unit: '%' })]
  expect(names(dayValues('device', [...checks, ...answers]))).toEqual(['rtt_avg', 'loss', 'SQL connect_time'])
  expect(dayValues('job', [])).toEqual([])
})
