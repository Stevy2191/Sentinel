import { describe, expect, it } from 'vitest'
import { count, narrow, reasonText, servicesText, upText, type HostPlan, type ServicePlan } from './plan'

const service = (name: string, outcome: ServicePlan['outcome']): ServicePlan => ({ name, outcome, command: 'c', waits_for: null, kind: null, notes: [], depends_on: [] })
const host = (name: string, part: Partial<HostPlan> = {}): HostPlan => ({ name, outcome: 'new', host_id: null, address: '10.20.1.5', check: 'icmp', check_port: null, folder_id: 1, parents: [], alerts_off: false, notes: [], services: [], ...part })

describe('the plan in words', () => {
  it('counts checks by what becomes of them', () => {
    expect(servicesText([service('a', 'new'), service('b', 'waiting'), service('c', 'new')])).toBe('2 new, 1 later')
    expect(servicesText([])).toBe('')
    expect(count(1, 'host')).toBe('1 host')
    expect(count(1200, 'check')).toBe('1,200 checks')
  })
  it('says how a host is watched and what a check waits for', () => {
    expect(upText(host('a'))).toBe('Ping')
    expect(upText(host('a', { check: 'tcp', check_port: 22 }))).toBe('Port 22')
    expect(reasonText({ waits_for: 'agent', text: '' })).toMatch(/agent/)
    expect(reasonText({ waits_for: null, text: 'No port.' })).toBe('No port.')
  })
  it('finds hosts by name, address or check', () => {
    const all = [host('web-01', { services: [service('SSH', 'new')] }), host('file-01', { outcome: 'out', address: 'files.example.org' })]
    expect(narrow(all, 'ssh', '').map((h) => h.name)).toEqual(['web-01'])
    expect(narrow(all, 'EXAMPLE', '').map((h) => h.name)).toEqual(['file-01'])
    expect(narrow(all, '', 'out')).toHaveLength(1)
  })
})
