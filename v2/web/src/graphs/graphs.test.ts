import { expect, it } from 'vitest'
import { EMPTY, csv, defaultLayout, readView, stacked, together, total, valueName, writeView, type GraphLine, type GraphValue, type SavedGraph } from './graphs'

const value = (id: number, metric: string, more: Partial<GraphValue> = {}): GraphValue => ({ id, host_id: 1, host: 'core-sw-01', service: '', device: false, metric, instance: '', unit: '', ...more })

it('names values the way people do', () => {
  expect(valueName(value(1, 'port.in', { device: true, instance: 'Te1/1/1' }))).toBe('Te1/1/1 in')
  expect(valueName(value(1, 'temperature', { device: true, instance: 'Temp 1' }))).toBe('Temperature, Temp 1')
  expect(valueName(value(1, 'rtt_avg', { service: 'Ping' }))).toBe('Ping: Round trip')
  expect(valueName(value(1, 'rtt_avg'))).toBe('Round trip')
})

it('adds up values that were read at slightly different moments', () => {
  const a: Array<[number, number]> = [[0, 1], [60, 2], [120, 3], [180, 4]]
  const b: Array<[number, number]> = [[10, 10], [70, 20], [250, 50]]
  expect(together([a, b], 0)).toEqual({ at: [0, 60, 120, 180, 240], values: [[1, 2, 3, 4, 4], [10, 20, 20, null, 50]] })
  expect(total([a, b], 60)).toEqual([[0, 11], [60, 22], [120, 23], [180, 24], [240, 54]])
  expect(stacked([a, b], 60)[1]).toEqual(total([a, b], 60))
  expect(total([[], []], 0)).toEqual([])
  // One is read every minute, the other every 5 minutes, and then not at all.
  const often: Array<[number, number]> = Array.from({ length: 41 }, (_, i) => [i * 60, 1])
  const seldom: Array<[number, number]> = [0, 300, 600, 900, 2100, 2400].map((t) => [t, 10])
  expect(total([often, seldom], 0).filter((p) => p[1] === 1).map((p) => p[0])).toEqual(Array.from({ length: 18 }, (_, i) => 1020 + i * 60))
})

it('writes a table a spreadsheet cannot run', () => {
  const line = (host: string, points: GraphLine['points']): GraphLine => ({ ...value(1, 'cpu_pct', { host, unit: '%' }), points, low: 0, average: 0, high: 0, p95: 0 })
  expect(csv([line('=1+1', [[0, 5]]), line('say "x"', [])], 60)).toBe('"Time (UTC)","\'=1+1 CPU (%)","say ""x"" CPU (%)"\r\n1970-01-01 00:00:00,5,\r\n')
})

it('lays out a host: health, busy ports, checks', () => {
  const values = [
    value(1, 'port.in', { device: true, instance: '0/1', unit: 'bps' }),
    value(2, 'port.out', { device: true, instance: '0/1', unit: 'bps' }),
    value(3, 'port.in', { device: true, instance: '0/2', unit: 'bps' }),
    value(4, 'temperature', { device: true, instance: 'Temp 1' }),
    value(5, 'temperature', { device: true, instance: 'Temp 2' }),
    value(6, 'cpu_pct', { device: true, unit: '%' }),
    value(7, 'rtt_avg', { unit: 'ms' }),
    value(8, 'loss', { unit: '%' }),
    value(9, 'response_time', { service: 'Web', unit: 'ms' }),
  ]
  const layout = defaultLayout(values, ['0/1'])
  expect(layout.map((g) => [g.title, g.values.map((v) => v.id)])).toEqual([
    ['CPU', [6]],
    ['Temperature', [4, 5]],
    ['0/1', [1, 2]],
    ['Host check: Round trip', [7]],
    ['Host check: Packet loss', [8]],
    ['Web: Response time', [9]],
  ])
})

it('keeps what the page shows in its address, and only what differs from the saved graph', () => {
  const saved: SavedGraph[] = [{ id: 3, name: 'Uplinks', owner: 'Alex', mine: true, may_edit: true, shared: false, content: { ...EMPTY, series: [1, 2], hours: 168, stack: true } }]
  const opened = readView(new URLSearchParams('graph=3'), saved)
  expect(opened.content).toEqual(saved[0]?.content)
  expect(writeView(opened, saved).toString()).toBe('graph=3')
  const changed = { ...opened, content: { ...opened.content, series: [2], stack: false }, between: [100, 200] as [number, number], spans: false, compare: true }
  expect(readView(writeView(changed, saved), saved)).toEqual({ ...changed })
  // An address people changed by hand.
  const odd = readView(new URLSearchParams('values=1,x,1,2&hours=99999&from=9&to=3&draw=pie'))
  expect(odd).toEqual({ host: null, saved: null, content: { ...EMPTY, series: [1, 2] }, between: null, spans: true, compare: false })
})
