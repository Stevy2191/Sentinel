import { describe, expect, it } from 'vitest'
import type { Offer } from '../devices/devices'
import { factsText, hostOf, toChoose, toMediaChecks } from './media'

const offer = (metric: string, more: Partial<Offer> = {}): Offer => ({ name: metric, params: metric ? { part: 'health', metric, instance: '' } : { part: 'answers', app: 'silo' }, recommend: 'watch', now: '', state: 'ok', value: null, unit: '', ...more })

describe('media servers', () => {
  it('says what was found', () => {
    expect(factsText([offer('media_titles'), offer('media_titles'), offer('media_uptime', { value: 3 * 86_400 })])).toBe('2 libraries, up for 3 days')
    expect(factsText([offer('media_titles')])).toBe('1 library')
    expect(factsText([])).toBe('')
  })

  it('gives the key to the first check only', () => {
    const offers = [offer(''), offer('media_errors'), offer('media_streams', { recommend: 'graph' })]
    expect(toMediaChecks(toChoose(offers), 'secret').map((c) => [c.kind, c.secrets])).toEqual([
      ['media', { token: 'secret' }],
      ['media', {}],
    ])
  })

  it('takes the host from the address', () => {
    expect(hostOf('https://media.example.org:8443/silo')).toEqual({ address: null, dns_name: 'media.example.org', name: 'media' })
    expect(hostOf('http://10.20.3.4:8090')).toEqual({ address: '10.20.3.4', dns_name: null, name: '' })
  })
})
