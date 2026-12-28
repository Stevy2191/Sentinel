import { describe, expect, it } from 'vitest'
import { appliesTo, covers, fromView, problemTargets, type Downtime, type TargetView } from './downtime'

const host = (name: string, id = 1): TargetView => ({ kind: 'host', id, group_id: null, name })
const d = (targets: TargetView[], hosts = targets.length, services = 0) => ({ targets, hosts, services }) as Downtime

describe('what a downtime is for', () => {
  it('names a few, and counts the rest', () => {
    expect(appliesTo(d([host('a'), host('b'), host('c')]))).toBe('a, b, c')
    expect(appliesTo(d([host('a'), host('b'), host('c'), host('e')]))).toBe('a, b and 2 more')
  })

  it('counts hosts only when the names do not show them', () => {
    expect(covers(d([host('a')]))).toBe('')
    expect(covers(d([{ kind: 'tag', id: 4, group_id: 2, name: 'Role: core' }], 12, 1))).toBe('12 hosts, 1 service')
  })

  it('sends back what it got, without what is out of sight', () => {
    expect(fromView({ kind: 'tag', id: 4, group_id: 2, name: 'Role: core' })).toEqual([{ name: 'Role: core', input: { kind: 'tag', group_id: 2, choice_id: 4 } }])
    expect(fromView({ kind: 'host', id: null, group_id: null, name: '' })).toEqual([])
  })

  it('takes the service of a problem, or else its host, once', () => {
    const on = { id: 7, name: 'nas-01' }
    const got = problemTargets([
      { host: on, service: 'Backup', service_id: 9 },
      { host: on, service: '', service_id: null },
      { host: on, service: 'Gone', service_id: null },
    ])
    expect(got.map((t) => t.name)).toEqual(['nas-01: Backup', 'nas-01'])
  })
})
