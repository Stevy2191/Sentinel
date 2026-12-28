import { expect, it } from 'vitest'
import { deviceName, fromBase64Url, toBase64Url } from './webauthn'

it('turns binary into base64url and back', () => {
  const bytes = Uint8Array.from({ length: 256 }, (_, i) => 255 - i)
  const text = toBase64Url(bytes.buffer)
  expect(text).not.toMatch(/[+/=]/)
  expect(new Uint8Array(fromBase64Url(text))).toEqual(bytes)
})

it('names the device', () => {
  expect(deviceName('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toBe('Windows PC')
  expect(deviceName('Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X)')).toBe('iPhone or iPad')
})
