import { describe, expect, it } from 'vitest'
import { withCheck } from './picks'
import { WHATS, fitting, mainOf, proposedName, targetOf, webUrl, type What } from './whats'

const what = (id: string): What => {
  const w = WHATS.find((x) => x.id === id)
  if (!w) throw new Error(id)
  return w
}
const filled = (id: string, text: string, params = {}) => {
  const w = what(id)
  if (!w.main) throw new Error(id)
  return mainOf(w, { ...w.main, params }, text)
}

it('completes a web address', () => {
  expect(['www.example.org', ' http://nas-01/ ', 'example.org:8443/health', ''].map(webUrl)).toEqual(['https://www.example.org', 'http://nas-01/', 'https://example.org:8443/health', ''])
})

describe('a website', () => {
  it('needs only its address', () => {
    expect(targetOf(what('website'), 'www.example.org/shop')).toEqual({ address: null, dns_name: 'www.example.org' })
    expect(targetOf(what('website'), '10.20.0.5:8443')).toEqual({ address: '10.20.0.5', dns_name: null })
    expect(proposedName(what('website'), 'https://shop.example.org/start')).toBe('shop.example.org')
    expect(filled('website', 'www.example.org/shop', { keyword: 'Cart' }).params).toEqual({ url: 'https://www.example.org/shop', keyword: 'Cart' })
  })
  it('leaves what is no address to the server', () => {
    expect(targetOf(what('website'), 'not a site')).toEqual({ address: null, dns_name: null })
    expect(filled('website', 'not a site').params.url).toBe('https://not a site')
  })
  it('looks for the certificate where the site is', () => {
    const cert = (text: string) => fitting(what('website'), what('website').picks, text).find((p) => p.id === 'cert')
    expect(cert('example.org')).toMatchObject({ on: true, params: {} })
    expect(cert('example.org:8443')?.params).toEqual({ port: '8443' })
    expect(cert('http://example.org')).toBeUndefined()
  })
})

describe('a domain', () => {
  it('is watched as typed, without www', () => {
    for (const text of ['example.co.uk', 'www.example.co.uk', 'https://www.example.co.uk/start']) {
      expect(filled('domain', text).params).toEqual({ domain: 'example.co.uk' })
      expect(proposedName(what('domain'), text)).toBe('example.co.uk')
    }
    // Here www is the domain itself.
    expect(filled('domain', 'www.org').params).toEqual({ domain: 'www.org' })
  })
})

it('names a port check after its port', () => {
  expect(filled('port', 'mail-01', { port: '25' }).name).toBe('Port 25')
  expect(filled('port', 'mail-01').name).toBe('Port')
})

it('looks up the DNS name as typed', () => {
  expect(filled('dns', '_dmarc.example.org', { type: 'TXT' }).params).toEqual({ type: 'TXT', name: '_dmarc.example.org' })
  expect(filled('dns', '10.20.0.2').params.name).toBe('10.20.0.2')
})

it('offers checks that need a name only with one, unless asked for', () => {
  const device = what('device')
  const kinds = (picks: What['picks'], text: string) => fitting(device, picks, text).map((p) => p.id)
  expect(kinds(device.picks, '10.20.0.2')).not.toContain('domain')
  expect(kinds(device.picks, 'core-sw-01.example.org')).toContain('domain')
  expect(kinds(withCheck('domain', device.picks), '10.20.0.2')).toContain('domain')
})
