import { describe, expect, it } from 'vitest'
import { addLink, linesOf, nameOf, placeText, titleOf, wayTo, type Found } from './find'

const device: Found = {
  mac: '00:06:5b:10:20:02',
  maker: 'Dell',
  made_up: false,
  host: null,
  in_sentinel: false,
  serial: null,
  says: null,
  addresses: [{ address: '10.20.50.32', dns: null, netbios: 'PC-FRONT-DESK' }],
  place: null,
}

describe('a device that was found', () => {
  it('is called by the best name there is', () => {
    expect(nameOf(device)).toBe('PC-FRONT-DESK')
    expect(nameOf({ ...device, says: 'desk', host: { id: 1, name: 'front-desk' } })).toBe('front-desk')
    expect(titleOf({ ...device, addresses: [] })).toBe('00:06:5b:10:20:02')
  })
  it('can be added when it has an address and is not there', () => {
    expect(addLink(device, '/tools/find?q=x')).toBe('/config/hosts/new?what=device&address=10.20.50.32&name=PC-FRONT-DESK&back=%2Ftools%2Ffind%3Fq%3Dx')
    expect(addLink({ ...device, in_sentinel: true }, '/')).toBeNull()
    expect(addLink({ ...device, addresses: [] }, '/')).toBeNull()
  })
  it('says how certain its place is', () => {
    expect(wayTo({ how: 'port', via: null })).toBe('')
    expect(wayTo({ how: 'access_point', via: 'ap-hq-12' })).toBe('Through ap-hq-12')
    expect(wayTo({ how: 'switch', via: null })).toBe('Behind another switch')
    expect(placeText({ on: { id: 1, name: 'sw' }, port: null })).toBe('sw')
    expect(placeText({ on: null, port: null })).toBe('A device you cannot see')
  })
})

it('reads the lines of a list', () => {
  expect(linesOf(' a \r\n\n b\n')).toEqual(['a', 'b'])
})
