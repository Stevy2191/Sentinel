import { describe, expect, it } from 'vitest'
import { split, subnetOf } from './subnet'
import { asText, realLoss, statsOf, type PathStep, type RunDetails } from './tools'

describe('subnetOf', () => {
  it('works out an IPv4 network in any form', () => {
    const it = subnetOf('10.20.50.32/22')
    expect(it).toEqual({ version: 4, network: '10.20.48.0', bits: 22, mask: '255.255.252.0', wildcard: '0.0.3.255', broadcast: '10.20.51.255', first: '10.20.48.1', last: '10.20.51.254', usable: 1022n, kind: 'Private' })
    expect(subnetOf(' 10.20.50.32 255.255.252.0 ')).toEqual(it)
    expect(subnetOf('10.20.50.32 0.0.3.255')).toEqual(it)
  })
  it('knows the smallest and the biggest', () => {
    expect(subnetOf('192.0.2.4/31')).toMatchObject({ first: '192.0.2.4', last: '192.0.2.5', usable: 2n, broadcast: null, kind: 'For examples' })
    expect(subnetOf('8.8.8.8')).toMatchObject({ bits: 32, usable: 1n, kind: 'Public' })
    expect(subnetOf('0.0.0.0/0')).toMatchObject({ mask: '0.0.0.0', wildcard: '255.255.255.255', last: '255.255.255.254' })
    expect(subnetOf('1.2.3.4 255.255.255.255')).toMatchObject({ bits: 32 })
  })
  it('works out an IPv6 network', () => {
    expect(subnetOf('2001:DB8:0:1::5/64')).toMatchObject({ version: 6, network: '2001:db8:0:1::', last: '2001:db8:0:1:ffff:ffff:ffff:ffff', usable: 1n << 64n, mask: null, kind: 'For examples' })
    expect(subnetOf('::1')).toMatchObject({ network: '::1', kind: 'This computer itself' })
    expect(subnetOf('fe80::1:0:0:1/128')?.network).toBe('fe80::1:0:0:1')
    expect(subnetOf('::ffff:10.20.1.2')?.network).toBe('::ffff:a14:102')
  })
  it('refuses the rest', () => {
    for (const no of ['', '10.20.50', '10.20.50.256', '10.20.50.1/33', '10.20.50.1 255.0.255.0', '1::2::3', '1:2:3:4:5:6:7:8::', 'hello', '10.0.0.0/8/9']) expect(subnetOf(no), no).toBeNull()
  })
  it('splits', () => {
    const net = subnetOf('10.20.48.0/22')
    if (!net) throw new Error('no network')
    expect(split(net, 24).parts.map((p) => p.network)).toEqual(['10.20.48.0', '10.20.49.0', '10.20.50.0', '10.20.51.0'])
    expect(split(net, 20)).toEqual({ parts: [], total: 0n })
    const many = split(net, 32)
    expect([many.parts.length, many.total]).toEqual([256, 1024n])
  })
})

describe('statsOf', () => {
  it('leaves out what did not come back', () => {
    expect(statsOf([2, null, 4, 8])).toEqual({ sent: 4, back: 3, loss: 25, last: 8, best: 2, average: 14 / 3, worst: 8, jitter: 3 })
    expect(statsOf([null])).toMatchObject({ loss: 100, best: null, average: null, jitter: null })
    expect(statsOf([])).toMatchObject({ loss: 0 })
  })
})

it('calls loss real only when it goes on to the end', () => {
  const step = (number: number, times_ms: Array<number | null>): PathStep => ({ number, addresses: [], times_ms })
  const steps = [step(1, [1, null]), step(2, [1, 1]), step(3, [null, 2]), step(4, [null, 3])]
  expect(steps.map((_, i) => realLoss(steps, i))).toEqual([false, false, true, true])
})

it('writes a path as text', () => {
  const details = {
    run: { tool: 'mtr', target: 'core-sw-01', address: '10.20.0.2', started_at: 1_800_000_000, error: null },
    found: { kind: 'path', reached: true, rounds: 2, asked: 2, steps: [{ number: 1, addresses: [], times_ms: [null, null] }, { number: 2, addresses: ['10.20.0.2'], times_ms: [1, 2] }], names: { '10.20.0.2': 'core.example.org' } },
    hosts: {},
  } as unknown as RunDetails
  expect(asText(details).split('\n')).toEqual([
    'MTR core-sw-01 (10.20.0.2), 2027-01-15 08:00 UTC',
    '   Address    Name              Lost  Best    Average  Worst',
    '1  *                            100%  —       —        —',
    '2  10.20.0.2  core.example.org  0%    1.0 ms  1.5 ms   2.0 ms',
  ])
})
