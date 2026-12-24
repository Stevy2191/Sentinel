import { describe, expect, it } from 'vitest'
import { WHATS } from '../add/whats'
import { HOST_KINDS, actionsOf, hostKind, settingFits, siteUrl } from './host-kinds'

// Those read over SNMP get theirs with "A network device" (H2).
const LATER = ['network', 'ups', 'printer']

it('has a form for every kind', () => {
  expect(WHATS.map((w) => [w.id, w.title])).toEqual(HOST_KINDS.filter((k) => !LATER.includes(k.kind)).map((k) => [k.kind, k.title]))
})

describe('quick actions', () => {
  it('fit what the host is', () => {
    expect(actionsOf({ kind: 'device', check_mode: 'icmp' }, [])).toContain('remote')
    expect(actionsOf({ kind: 'domain', check_mode: 'icmp' }, [{ kind: 'domain' }])).toEqual(['check'])
    expect(actionsOf({ kind: 'website', check_mode: 'none' }, undefined)).toEqual(['check', 'site', 'ping', 'traceroute'])
  })
  it('do not offer to run a job', () => {
    expect(actionsOf({ kind: 'job', check_mode: 'none' }, [{ kind: 'push' }])).toEqual([])
    expect(actionsOf({ kind: 'job', check_mode: 'none' }, [{ kind: 'push' }, { kind: 'http' }])).toEqual(['check'])
  })
  it('treat an unknown kind as a device', () => expect(hostKind('toaster').kind).toBe('device'))
})

it('leaves out settings for devices', () => {
  expect(settingFits('domain', 'web.link')).toBe(false)
  expect(settingFits('domain', 'check.interval_seconds')).toBe(true)
  expect(settingFits('device', 'web.link')).toBe(true)
  expect(settingFits('ups', 'snmp.port')).toBe(true)
})

it('opens the page that is checked', () => {
  const at = { address: null, dns_name: 'www.example.org' }
  expect(siteUrl(at, [{ kind: 'tls', params: {} }, { kind: 'http', params: { url: 'http://www.example.org:8080/shop' } }])).toBe('http://www.example.org:8080/shop')
  expect(siteUrl(at, [{ kind: 'http', params: { url: '/health' } }])).toBe('https://www.example.org/health')
  expect(siteUrl({ address: '2001:db8::1', dns_name: null }, [])).toBe('https://[2001:db8::1]/')
  expect(siteUrl(at, [{ kind: 'http', params: { url: 'javascript:alert(1)' } }])).toBeNull()
  expect(siteUrl({ address: null, dns_name: null }, [])).toBeNull()
})
