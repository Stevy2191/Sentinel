import { describe, expect, it } from 'vitest'
import { articles } from 'virtual:help'
import { createHelpSearch, excerpt } from './search'

const search = createHelpSearch(articles)
const top = (q: string) => search(q)[0]?.article.slug

describe('help search (over the real articles)', () => {
  it.each([
    ['passkey', 'passkeys'],
    ['paskey', 'passkeys'],
    ['certficate', 'certificate-checks'],
    ['how do I set up a reverse proxy?', 'reverse-proxy'],
    ['ssl', 'certificate-checks'],
    ['domain', 'domain-expiry'],
    ['api token', 'api-tokens'],
    ['clone host', 'bulk-edit-and-clone'],
    ['login animation not working', 'troubleshooting'],
    ['orbs', 'troubleshooting'],
    ['background not moving', 'troubleshooting'],
  ])('%s finds %s first', (q, slug) => expect(top(q)).toBe(slug))

  it('shows the top of an article for its title', () => {
    expect(search('passkeys')[0]?.section.id).toBe('')
  })

  it.each(['pause a host', 'puase a host'])('finds the right heading for %s', (q) => {
    const hit = search(q).find((h) => h.article.slug === 'hosts')
    expect(hit?.section.id).toBe('enable-disable-pause')
  })

  it('finds nothing for nothing or nonsense', () => {
    expect(search('  ')).toEqual([])
    expect(search('how do I')).toEqual([])
    expect(search('xyzzyplugh')).toEqual([])
  })
})

it('cuts an excerpt around the match on word boundaries', () => {
  const text = `${'before '.repeat(30)}needle ${'after '.repeat(40)}`.trim()
  const e = excerpt(text, ['needle'])
  expect(e).toContain('needle')
  expect(e.startsWith('…before')).toBe(true)
  expect(e.endsWith('after…')).toBe(true)
})
