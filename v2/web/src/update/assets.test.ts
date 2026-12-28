import { describe, expect, it } from 'vitest'
import { assetsIn, isOtherBuild } from './assets'

const page = (js: string, css = 'a') =>
  `<title>Sentinel</title><script type="module" crossorigin src="/assets/index-${js}.js"></script><link rel="stylesheet" crossorigin href="/assets/index-${css}.css"><link rel="icon" href="/logo.svg">`

describe('was Sentinel updated', () => {
  const mine = [...assetsIn(page('1')), '/assets/Hosts-9.js']

  it('not while the server hands out the files this page has', () => {
    expect(assetsIn(page('1'))).toEqual(['/assets/index-1.js', '/assets/index-a.css'])
    expect(isOtherBuild(page('1'), mine)).toBe(false)
  })
  it('yes when its script or only its styles are others', () => {
    expect(isOtherBuild(page('2'), mine)).toBe(true)
    expect(isOtherBuild(page('1', 'b'), mine)).toBe(true)
  })
  it("a proxy's own page does not count", () => {
    expect(isOtherBuild('<title>Sign in</title><script src="/assets/proxy.js"></script>', mine)).toBe(false)
    expect(isOtherBuild('<title>Sentinel</title><p>Not installed</p>', mine)).toBe(false)
  })
})
