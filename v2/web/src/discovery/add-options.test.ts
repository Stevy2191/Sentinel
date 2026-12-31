import { describe, expect, it } from 'vitest'
import { NOTHING, common, draftOf, firstValue, sameNames, toWish, unfilled } from './add-options'
import { checkSorts, withoutSort } from './check-sorts'
import type { Found } from './discovery'
import { SETTINGS } from '../inventory/settings'

const health = (name: string, metric: string) => ({ name, kind: 'snmp', params: { part: 'health', metric, instance: name } })
const found = (id: number, name: string): Found => ({
  id, name, address: `10.20.0.${id}`, addresses: [], dns_name: null, netbios: null, snmp: null, mac: null, maker: null, facts: {} as Found['facts'], description: null, ssh: null, web: null,
  kind: 'network', profile: null, credential: null, services: [], checks: [{ name: 'Ping', kind: 'icmp', params: {} }, health('Fan 1', 'fan_speed'), health('Fan 2', 'fan_speed')],
  via: [], folder: { id: 3, name: 'HQ' }, scan: null, first_seen: 0, last_seen: 0, ignored: null, not_added: null,
})
const setting = (key: string) => {
  const def = SETTINGS.find((s) => s.key === key)
  if (!def) throw new Error(key)
  return def
}

describe('options for found devices', () => {
  it('sends what was chosen', () => {
    const d = { ...draftOf(found(1, 'sw-01')), name: ' sw-09 ', folder: 7, without: ['Fan 2'] }
    const shared = { tags: { 2: '5', 3: '' }, labels: 'rack:A1', settings: { 'check.interval_seconds': '300', 'config.backup': 'true' }, parents: [{ id: 8, name: 'core' }] }
    expect(toWish(d, shared)).toEqual({
      id: 1, name: 'sw-09', kind: 'network', folder_id: 7, checks: ['Ping', 'Fan 1'],
      tags: [{ group_id: 2, choice_id: 5 }], labels: { rack: 'A1' }, settings: { 'check.interval_seconds': 300, 'config.backup': true }, parents: [8],
    })
    expect(toWish(draftOf(found(1, 'a')), NOTHING)).toMatchObject({ folder_id: 3, tags: [], labels: {}, settings: {}, parents: [] })
  })

  it('starts a setting with what the folder gives', () => {
    expect(firstValue(setting('check.interval_seconds'), 60)).toBe('60')
    expect(firstValue(setting('config.backup'), undefined)).toBe('false')
    expect(firstValue(setting('config.system'), undefined)).toBe('auto')
    expect(unfilled({ 'check.interval_seconds': ' ', 'web.link': '' })).toEqual(['Check every'])
  })

  it('finds what they have in common and names that are taken twice', () => {
    expect(common([3, 3])).toBe(3)
    expect(common([3, 4])).toBeNull()
    expect([...sameNames([draftOf(found(1, 'SW')), draftOf(found(2, 'sw')), draftOf(found(3, 'x'))])]).toEqual(['sw'])
  })

  it('takes one sort of check in or out on all', () => {
    const two = [draftOf(found(1, 'a')), { ...draftOf(found(2, 'b')), without: ['Fan 1', 'Fan 2'] }].map((d) => ({ checks: d.found.checks, without: d.without }))
    expect(checkSorts(two).map((s) => [s.hosts, s.on])).toEqual([[2, 2], [2, 1]])
    const fan = checkSorts(two)[1]?.key ?? ''
    expect(two.map((o) => withoutSort(o, fan, false))).toEqual([['Fan 1', 'Fan 2'], ['Fan 1', 'Fan 2']])
    expect(two.map((o) => withoutSort(o, fan, true))).toEqual([[], []])
  })
})
