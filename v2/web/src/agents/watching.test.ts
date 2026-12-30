import { expect, test } from 'vitest'
import type { DeviceOffer } from '../devices/offers'
import { changesOf, watchables } from './watching'

const offer = (metric: string, status: DeviceOffer['status'], more: Partial<DeviceOffer> = {}): DeviceOffer => ({ kind: 'agent', metric, instance: '', name: metric, status, service_id: null, gone_at: null, ignored: null, ...more })

const OFFERS = [
  offer('cpu', 'watched', { service_id: 11 }),
  offer('memory', 'watched', { service_id: 12 }),
  offer('swap', 'available'),
  offer('network_in', 'new'),
  offer('load', 'ignored'),
  offer('temperature', 'available', { kind: 'snmp' }),
]

test('what is watched comes first, the rest in groups', () => {
  const { watched, more } = watchables([], OFFERS)
  expect(watched.map((w) => w.name)).toEqual(['cpu', 'memory'])
  expect(more.map((g) => [g.title, g.items.map((w) => w.name)])).toEqual([
    ['CPU, memory and storage', ['swap']],
    ['Network', ['network_in']],
  ])
})

test('saving sends only what was changed', () => {
  const { watched, more } = watchables([], OFFERS)
  const all = [...watched, ...more.flatMap((g) => g.items)]
  const key = (metric: string) => all.find((w) => w.offer.metric === metric)?.key ?? ''
  expect(changesOf(all, new Map())).toEqual({ watch: [], remove: [] })
  const changed = new Map([
    [key('cpu'), false],
    // Changed, and changed back.
    [key('memory'), true],
    [key('swap'), true],
  ])
  const { watch, remove } = changesOf(all, changed)
  expect(watch.map((o) => o.metric)).toEqual(['swap'])
  expect(remove).toEqual([11])
})
