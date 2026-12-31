import { expect, test } from 'vitest'
import { groupChecks, groupsOf, nameOf, rowsOf, toHost, twice, withSort, type Line, type Looked, type Row } from './several'

const line = (n: number, more: Partial<Line> = {}): Line => ({ line: n, name: null, address: `10.20.0.${n}`, dns_name: null, folder: null, labels: {}, host: null, error: null, ...more })
const seen = (more: Partial<Looked> = {}): Looked => ({ result: 'found', message: '', address: null, name: null, kind: 'device', profile: null, facts: {} as Looked['facts'], snmp: null, web: null, credential: null, checks: [{ name: 'Ping', kind: 'icmp', params: {} }], check_port: null, ...more })
const temperature = (n: number) => ({ name: `Temperature: ${n}`, kind: 'snmp', params: { part: 'health', metric: 'temperature', instance: String(n) } })
const cisco = seen({ kind: 'network', profile: { id: 'cisco', name: 'Cisco IOS' }, credential: { id: 4, name: 'ro' }, checks: [...seen().checks, temperature(1), temperature(2)] })

function rows(): Row[] {
  const all = rowsOf([line(1), line(2), line(3), line(4, { host: { id: 9, name: 'old' } }), line(5, { error: 'no' }), line(6)])
  const looks = [seen(), cisco, cisco, null, null, seen({ result: 'silent' })]
  return all.map((r, n) => ({ ...r, seen: looks[n] ?? null }))
}

test('what is alike is one group, and what does not go in is in none', () => {
  expect(groupsOf(rows()).map((g) => [g.title, g.rows.map((r) => r.line)])).toEqual([
    ['Cisco IOS', [2, 3]],
    ['No answer over SNMP', [1]],
  ])
  const empty = rows().map((r) => (r.line === 1 ? { ...r, seen: seen({ snmp: 'It gives no data.' }) } : r))
  expect(groupsOf(empty).map((g) => g.title)).toEqual(['Cisco IOS', 'No data over SNMP'])
  const anyway = rows().map((r) => (r.line === 6 ? { ...r, anyway: true } : r))
  expect(groupsOf(anyway).at(-1)?.title).toBe('Did not answer')
  expect(toHost(anyway[5] as Row, 1).services.map((s) => s.name)).toEqual(['Ping'])
})

test('one box for many checks of a sort, on all of the group', () => {
  const [, a, b] = rows() as [Row, Row, Row]
  const key = 'snmp temperature'
  expect(groupChecks([a, b]).find((c) => c.key === key)).toMatchObject({ hosts: 2, on: 2 })
  const off = withSort(a, key, false)
  expect(groupChecks([off, b]).find((c) => c.key === key)).toMatchObject({ hosts: 2, on: 1 })
  const sent = toHost(off, 7)
  expect(sent).toMatchObject({ folder_id: 7, kind: 'network', check_mode: 'icmp', credential_id: undefined })
  expect(sent.services).toHaveLength(1)
  expect(toHost(withSort(off, key, true), 7)).toMatchObject({ credential_id: 4 })
})

test('names: typed, from the list, from the device, else the address', () => {
  const [r] = rows() as [Row]
  expect(nameOf(r)).toBe('10.20.0.1')
  const named = { ...r, seen: seen({ name: 'srv-01', check_port: 22 }) }
  expect(nameOf(named)).toBe('srv-01')
  expect(toHost(named, 1)).toMatchObject({ check_mode: 'tcp', check_port: 22 })
  expect(nameOf({ ...named, name: 'app' })).toBe('app')
  const other = { ...named, key: 8, typed: { name: 'SRV-01 ' } }
  expect([...twice([named, other])]).toEqual(['srv-01'])
})
