import { describe, expect, it } from 'vitest'
import { ApiError } from '../api/client'
import { OFFERED, errorOf, nameFrom, parseTarget, titleOf, toService, withCheck } from './picks'

describe('parseTarget', () => {
  it('tells addresses from names', () => {
    expect(parseTarget(' 10.20.0.2 ')).toEqual({ address: '10.20.0.2', dns_name: null })
    expect(parseTarget('2001:db8::1')).toEqual({ address: '2001:db8::1', dns_name: null })
    expect(parseTarget('core-sw-01.example.org')).toEqual({ address: null, dns_name: 'core-sw-01.example.org' })
    expect(parseTarget('https://www.example.org/start?x=1')).toEqual({ address: null, dns_name: 'www.example.org' })
    expect(parseTarget('https://[2001:db8::1]/')).toEqual({ address: '2001:db8::1', dns_name: null })
    expect(parseTarget('')).toEqual({ address: null, dns_name: null })
  })
})

it('proposes a name', () => {
  expect(['core-sw-01.example.org', 'www.example.org', 'example.org', 'nas', '10.20.0.2'].map(nameFrom)).toEqual(['core-sw-01', 'www.example.org', 'example.org', 'nas', ''])
})

describe('withCheck', () => {
  it('chooses the one on offer instead of adding a second', () => {
    const picks = withCheck('domain', OFFERED)
    expect(picks).toHaveLength(OFFERED.length)
    expect(picks.find((p) => p.id === 'domain')).toMatchObject({ on: true, open: true, name: 'Domain expiry', named: false })
  })
  it('numbers only names that are in use', () => {
    expect(withCheck('icmp', OFFERED).at(-1)?.name).toBe('Ping 2')
    expect(withCheck('push', OFFERED).at(-1)?.name).toBe('Push')
    expect(withCheck('domain', [], ['Domain expiry']).at(-1)?.name).toBe('Domain expiry 2')
  })
  it('gives each its own id, also after one is renamed or removed', () => {
    const two = withCheck('tcp', withCheck('tcp', []).map((p) => ({ ...p, name: 'Mail' })))
    expect(two.map((p) => p.name)).toEqual(['Mail', 'Port'])
    const again = withCheck('tcp', two.slice(1))
    expect(new Set(again.map((p) => p.id)).size).toBe(2)
  })
})

it('calls a check what the person calls it', () => {
  const [ping] = OFFERED
  expect(ping && titleOf(ping)).toBe('Ping speed and loss')
  expect(ping && titleOf({ ...ping, name: 'Line to HQ' })).toBe('Line to HQ')
  expect(ping && titleOf({ ...ping, name: ' ' })).toBe('Ping speed and loss')
})

it('sends only secrets that apply', () => {
  const [http] = withCheck('http', [])
  if (!http) throw new Error('nothing was added')
  const p = { ...http, params: { url: '/', auth: 'bearer' }, secrets: { token: 'example', password: 'left over' } }
  expect(toService(p).secrets).toEqual({ token: 'example' })
})

it('finds the messages of one check', () => {
  const e = new ApiError(422, 'validation', 'no', { name: 'taken', 'services.1.params.port': 'a', 'services.10.name': 'b' })
  expect(errorOf(e, 1)?.fields).toEqual({ 'params.port': 'a' })
  expect(errorOf(e, 0)).toBeNull()
})
