import { describe, expect, it } from 'vitest'
import { keepsTyped, type Found } from './address'

const found = (exact: boolean): Found => ({ label: 'Main Street, Springfield', address: 'Main Street, Springfield', exact, latitude: 1, longitude: 2 })

describe('the address after a search', () => {
  it('keeps a house number that was not found', () => {
    expect(keepsTyped('100 Main Street', found(false))).toBe(true)
  })
  it('is the one that was found otherwise', () => {
    expect(keepsTyped('100 main st', found(true))).toBe(false)
    expect(keepsTyped('main st', found(false))).toBe(false)
  })
})
