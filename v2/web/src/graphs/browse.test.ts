import { expect, it } from 'vitest'
import type { Port } from '../devices/ports'
import { browse } from './browse'
import type { GraphValue } from './graphs'

let id = 0
const v = (metric: string, instance = '', more: Partial<GraphValue> = {}): GraphValue => ({ id: ++id, host_id: 1, host: 'h', service: '', device: true, metric, instance, unit: '', ...more })
const port = (n: number, name: string, description = '') => ({ id: n, name, long_name: `Port ${n}`, description, kind: 'physical', speed_bps: 1e9 }) as Port

it('lists what a device measures in plain groups', () => {
  const all = browse(
    [
      v('temperature', 'Temp 1'),
      v('temperature', 'Temp 2'),
      v('cpu_pct'),
      v('self_made_thing'),
      v('part_state', 'Fan'),
      ...['port.in', 'port.out', 'port.in_used', 'port.in_errors', 'port.in_unicast'].map((m) => v(m, '0/2')),
      v('port.in', 'Port 1'),
      v('rtt_avg', '', { device: false, unit: 'ms' }),
      v('loss', '', { device: false, unit: '%' }),
      v('response_time', '', { device: false, service: 'Web', unit: 'ms' }),
    ],
    [port(1, '0/1'), port(2, '0/2', 'Camera recorder'), port(3, '0/3')],
  )
  expect(all.health.map((i) => [i.name, i.values.length])).toEqual([['CPU', 1], ['Temperature', 2]])
  expect(all.rest.map((i) => i.name)).toEqual(['Self made thing'])
  // In the order of the ports; one that measured nothing is left out.
  expect(all.ports.map((p) => [p.name, p.detail, p.more.map((m) => m.name)])).toEqual([
    ['0/1', '', ['Traffic']],
    ['0/2', 'Camera recorder', ['Traffic', 'Errors and discards', 'Packets per second']],
  ])
  expect(all.checks.map((i) => i.name)).toEqual(['Host check: round trip', 'Host check: packet loss', 'Web'])
})
