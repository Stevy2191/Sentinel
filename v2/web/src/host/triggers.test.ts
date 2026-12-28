import { describe, expect, it } from 'vitest'
import { metricNames, metricText, span, splitAt } from './triggers'

describe('metricText', () => {
  it('quotes an instance only when it has to', () => {
    expect(metricText({ metric: 'rtt_avg', instance: '' })).toBe('rtt_avg')
    expect(metricText({ metric: 'if_in_bps', instance: 'Gi1/0/1' })).toBe('if_in_bps[Gi1/0/1]')
    expect(metricText({ metric: 'disk_used_pct', instance: 'C:\\' })).toBe('disk_used_pct["C:\\\\"]')
    expect(metricText({ metric: 'x', instance: 'say "hi"' })).toBe('x["say \\"hi\\""]')
  })
})

it('splits at characters, not code units', () => {
  expect(splitAt('😀 > x', 2)).toEqual(['😀 ', '>', ' x'])
  expect(splitAt('avg(', 4)).toEqual(['avg(', ' ', ''])
})

it('says how long', () => {
  expect([30, 300, 5400, 7200, 90_000, 0].map(span)).toEqual(['30 s', '5 min', '1 h 30 min', '2 h', '1 d 1 h', '0 s'])
})

it('lists a name once', () => {
  const m = { metric: 'loss', instance: '', unit: '%' }
  expect(metricNames([{ ...m, service: '' }, { ...m, service: 'Ping' }])).toEqual([{ text: 'loss', from: 'Host check (%), Ping (%)' }])
})
