import { describe, expect, it } from 'vitest'
import { ApiError } from '../api/client'
import { OFFERED, chosen, errorOf, extraPick, nameFrom, parseTarget, toService } from './picks'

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

it('leaves out checks that need a name', () => {
  const all = OFFERED.map((p) => ({ ...p, on: true }))
  expect(chosen(all, true)).toHaveLength(OFFERED.length)
  expect(chosen(all, false).some((p) => p.kind === 'domain')).toBe(false)
})

it('names a second check of a kind apart', () => {
  expect(extraPick('icmp', OFFERED).name).toBe('Ping 2')
  expect(extraPick('push', OFFERED).name).toBe('Push')
})

it('sends only secrets that apply', () => {
  const p = { ...extraPick('http', []), params: { url: '/', auth: 'bearer' }, secrets: { token: 'example', password: 'left over' } }
  expect(toService(p).secrets).toEqual({ token: 'example' })
})

it('finds the messages of one check', () => {
  const e = new ApiError(422, 'validation', 'no', { name: 'taken', 'services.1.params.port': 'a', 'services.10.name': 'b' })
  expect(errorOf(e, 1)?.fields).toEqual({ 'params.port': 'a' })
  expect(errorOf(e, 0)).toBeNull()
})
