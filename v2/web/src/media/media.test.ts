import { describe, expect, it } from 'vitest'
import type { Offer } from '../devices/devices'
import type { DeviceValue } from '../devices/ports'
import { factsText, hostOf, librariesOf, logUrl, nodesOf, partsOf, toChoose, toMediaChecks } from './media'

const offer = (metric: string, more: Partial<Offer> = {}): Offer => ({ name: metric, params: metric ? { part: 'health', metric, instance: '' } : { part: 'answers', app: 'silo' }, recommend: 'watch', now: '', state: 'ok', value: null, unit: '', ...more })

describe('media servers', () => {
  it('knows where the log is', () => {
    expect(logUrl({ app: 'silo', url: 'https://media.example.org/' }, 'warning')).toBe('https://media.example.org/admin/logs?level=warn')
    expect(logUrl({ app: 'silo', url: 'https://example.org/silo' }, 'error')).toBe('https://example.org/silo/admin/logs?level=error')
    expect(logUrl({ app: 'other', url: 'https://example.org' }, 'error')).toBeUndefined()
  })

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

  it('lists libraries, parts and nodes, without those that are gone', () => {
    const value = (metric: string, instance: string, now: number | string, at = 10_000): DeviceValue => ({ metric, instance, label: '', unit: '', value: typeof now === 'number' ? now : null, text: typeof now === 'string' ? now : null, low: null, high: null, at })
    expect(librariesOf([value('media_titles', 'Shows', 20), value('media_titles', 'Movies', 12), value('media_added', 'Movies', 3), value('media_titles', 'Old', 1, 100)])).toEqual([
      { name: 'Movies', titles: 12, added: 3 },
      { name: 'Shows', titles: 20, added: null },
    ])
    expect(partsOf([value('media_part_state', 'Redis', 'stopped'), value('media_part_state', 'PostgreSQL', 'running'), value('media_part_ms', 'PostgreSQL', 0.17)])).toEqual([
      { name: 'PostgreSQL', state: 'running', more: '0.2 ms' },
      { name: 'Redis', state: 'stopped', more: '' },
    ])
    expect(nodesOf([value('media_node_state', 'gpu-01', 'running'), value('media_node_jobs', 'gpu-01', 1)])).toEqual([{ name: 'gpu-01', state: 'running', more: '1 job' }])
    expect(librariesOf([])).toEqual([])
  })
})
