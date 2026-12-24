import { describe, expect, it } from 'vitest'
import { FEW, rowsFor } from './picking'

describe('rows a picker asks for', () => {
  it('leaves room for those that are taken', () => {
    expect(rowsFor(0)).toBe(50)
    for (const taken of [1, 30, 31, 100, 480]) expect(rowsFor(taken)).toBeGreaterThanOrEqual(FEW + taken)
  })
  it('never asks for more than the server gives', () => {
    expect(rowsFor(481)).toBe(500)
    expect(rowsFor(1000)).toBe(500)
  })
})
