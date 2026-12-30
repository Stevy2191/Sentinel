import { expect, test } from 'vitest'
import type { DeviceValue } from '../devices/ports'
import type { DeviceOffer } from '../devices/offers'
import type { ServiceStatus } from '../status/types'
import { clockText, containersOf, diskTrouble, failedText, flowsOf, fullIn, narrowed, networkTrouble, openText, portText, portsOf, raidOf, servicesOf, stateChoices, systemTrouble, upFor, worstOf } from './server'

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

test('a service that nobody monitors is in no trouble', () => {
  const value = (instance: string, text: string) => ({ metric: 'service_state', instance, text, at: 10_000 }) as DeviceValue
  const offer = (instance: string, service_id: number | null = null, metric = 'service_state') => ({ kind: 'agent', metric, instance, service_id, ignored: { by: 'sam', at: 1, reason: '' } }) as DeviceOffer
  const values = [value('cron', 'running'), value('snapd', 'stopped'), value('backup', 'failed')]
  // One with a check of its own is monitored, whatever was said before that.
  const offers = [offer('snapd'), offer('backup', 7), offer('cron', null, 'job_state')]
  const found = servicesOf(values, offers)
  expect(found.map((s) => [s.name, !!s.off])).toEqual([
    ['backup', false],
    ['snapd', true],
    ['cron', false],
  ])
  expect(failedText(found)).toBe('1 in trouble · 1 not monitored')
  expect(narrowed(found, '', 'trouble').map((s) => s.name)).toEqual(['backup'])
  const last = (all: typeof found) => [...all].sort((a, b) => worstOf(a) - worstOf(b)).at(-1)?.name
  expect(last(found)).toBe('snapd')
  expect(last(found.map((s) => ({ ...s, stays: true })))).toBe('cron')
  const all = { kind: 'agent', metric: 'services_trouble', instance: '', service_id: 5, ignored: null } as DeviceOffer
  expect(systemTrouble(values, [...offers, all], [{ id: 5, state: 'warning' } as ServiceStatus])).toEqual({ bad: 1, mild: true })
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
  const unknown = { health: null, up: null, image: null, imageAge: null, ports: [], addresses: [], network: null, disk: null }
  expect(found).toEqual([
    { ...unknown, name: 'mailer', state: 'stopped', more: 'exit code 1', cpu: null, memory: null, restarts: 7 },
    { ...unknown, name: 'web', state: 'running', more: '', cpu: 4, memory: 3e8, restarts: 0 },
  ])
})

test('containers, with what a newer agent says about each', () => {
  const value = (metric: string, instance: string, said: string | number, at = 10_000) => ({ metric, instance, text: typeof said === 'string' ? said : null, value: typeof said === 'number' ? said : null, at }) as DeviceValue
  const [api, web] = containersOf([
    value('container_state', 'web', 'running'),
    value('container_health', 'web', 'healthy'),
    value('container_image', 'web', 'nginx:1.29'),
    value('container_ports', 'web', '127.0.0.1:53:53/udp, 8080:80'),
    value('container_image_age', 'web', 9_000_000),
    value('container_address', 'web', '172.20.0.2'),
    value('container_uptime', 'web', 200_000),
    value('container_in', 'web', 800),
    value('container_out', 'web', 0),
    value('container_read', 'web', 5, 5_000),
    value('container_written', 'web', 5),
    value('container_state', 'api', 'unhealthy'),
    value('container_ports', 'api', 'none'),
  ])
  expect(web).toMatchObject({ state: 'running', health: 'healthy', up: 200_000, image: 'nginx:1.29', imageAge: 9_000_000, addresses: ['172.20.0.2'], network: [800, 0], disk: null })
  expect(web?.ports.map(portText)).toEqual(['127.0.0.1:53 → 53/udp', '8080 → 80'])
  // It runs, and is in trouble all the same.
  expect(api).toMatchObject({ state: 'running', health: 'unhealthy', ports: [] })
  expect(narrowed([api!, web!], '', 'trouble')).toEqual([api])
  expect(narrowed([api!, web!], 'NGINX', '')).toEqual([web])
  expect(upFor(200_000)).toBe('2 days')
  expect(upFor(7_500)).toBe('2 h 5 min')
})

test('open ports, with the container that is behind one of Docker', () => {
  const value = (metric: string, instance: string, text: string) => ({ metric, instance, text, value: null, at: 10_000 }) as DeviceValue
  const values = [
    value('listening_port', '5432/tcp', 'this server only, postgresql'),
    value('listening_port', '8080/tcp', 'open to the network, docker'),
    value('listening_port', '443/tcp', 'open to the network, nginx'),
    value('listening_port', '53/udp', 'this server only, docker'),
    value('listening_port', '53/tcp', 'open to the network'),
    value('container_state', 'web', 'running'),
    value('container_ports', 'web', '127.0.0.1:53:5353/udp, 8080:80'),
  ]
  const ports = portsOf(values, containersOf(values))
  expect(ports.map((p) => [p.name, p.state, p.program])).toEqual([
    ['53/tcp', 'open to the network', ''],
    ['443/tcp', 'open to the network', 'nginx'],
    ['8080/tcp', 'open to the network', 'container web'],
    ['53/udp', 'this server only', 'container web'],
    ['5432/tcp', 'this server only', 'postgresql'],
  ])
  expect(openText(ports)).toBe('3 open to the network')
  expect(narrowed(ports, 'nginx', '')).toHaveLength(1)
  expect(stateChoices(ports).map((c) => c.label)).toEqual(['open to the network (3)', 'this server only (2)'])
})

test('disks that work together, the worst first', () => {
  const value = (instance: string, text: string) => ({ metric: 'raid_state', instance, text, value: null, at: 10_000 }) as DeviceValue
  const found = raidOf([value('md0', 'healthy, being checked 25 %'), value('md1', 'rebuilding, 12 %'), value('tank', 'degraded, see zpool status')])
  expect(found.map((r) => [r.name, r.state, r.more])).toEqual([
    ['tank', 'degraded', 'see zpool status'],
    ['md1', 'rebuilding', '12 %'],
    ['md0', 'healthy', 'being checked 25 %'],
  ])
  expect(failedText(found)).toBe('2 in trouble')
})

test('a long list is searched and filtered by state', () => {
  const found = Object.entries({ mailer: 'stopped', 'web-api': 'unhealthy', web: 'running', 'old-job': 'ended' }).map(([name, state]) => ({ name, state, more: '' }))
  const names = (words: string, state: string) => narrowed(found, words, state).map((s) => s.name)
  expect(names('', '')).toHaveLength(4)
  expect(names('API  web', '')).toEqual(['web-api'])
  expect(names('', 'trouble')).toEqual(['mailer', 'web-api'])
  expect(names('web', 'running')).toEqual(['web'])
  expect(stateChoices(found).map((c) => c.label)).toEqual(['in trouble (2)', 'stopped (1)', 'unhealthy (1)', 'running (1)', 'ended (1)'])
})

test('what goes through each card, without one that is gone', () => {
  const value = (metric: string, instance: string, n: number, at = 10_000) => ({ metric, instance, text: null, value: n, at }) as DeviceValue
  const found = flowsOf([value('network_in', 'eth10', 5), value('network_in', 'eth2', 1), value('network_out', 'eth2', 2), value('network_in', 'old0', 9, 5_000), value('cpu_pct', '', 9)], ['network_in', 'network_out'])
  expect(found).toEqual([
    { name: 'eth2', now: { network_in: 1, network_out: 2 } },
    { name: 'eth10', now: { network_in: 5 } },
  ])
  expect(flowsOf([], ['network_in'])).toEqual([])
})

test('what is wrong behind a tab', () => {
  const offer = (metric: string, service_id: number | null, kind = 'agent') => ({ kind, metric, instance: '', service_id }) as DeviceOffer
  const check = (id: number, state: string) => ({ id, state }) as ServiceStatus
  const word = (metric: string, instance: string, text: string) => ({ metric, instance, text, value: null, at: 10_000 }) as DeviceValue
  const offers = [offer('storage_pct', 1), offer('disk_busy_pct', 2), offer('network_errors', 3), offer('storage_pct', 4, 'snmp'), offer('services_trouble', 5), offer('service_state', 6), offer('container_state', 7), offer('containers_trouble', null)]
  expect(diskTrouble(offers, [check(1, 'warning'), check(2, 'ok'), check(4, 'critical')])).toEqual({ bad: 1, mild: true })
  expect(networkTrouble(offers, [check(3, 'critical')])).toEqual({ bad: 1, mild: false })
  const values = [word('service_state', 'backup', 'failed'), word('service_state', 'sync', 'stopped'), word('service_state', 'cron', 'running'), word('container_state', 'web', 'stopped')]
  // The check of all services and that of one of them are about the same two.
  expect(systemTrouble(values, offers, [check(5, 'critical'), check(6, 'critical')])).toEqual({ bad: 2, mild: false })
  // The container is stopped, but no check watches it.
  expect(systemTrouble(values, offers, [check(5, 'ok'), check(7, 'ok')])).toEqual({ bad: 0, mild: true })
})
