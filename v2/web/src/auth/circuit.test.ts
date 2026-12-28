import { describe, expect, test } from 'vitest'
import { HEIGHT, LIVE, QUIET, WIDTH, offset } from './circuit'

describe('the circuit behind the sign-in card', () => {
  test('parallel lines stay evenly spaced around a bend', () => {
    const moved = offset([[0, 0], [100, 0], [200, 100]], 10)
    expect(moved[0]).toEqual([0, 10])
    expect(moved[1]?.[0]).toBeCloseTo(100 - 10 * Math.tan(Math.PI / 8))
    expect(moved[1]?.[1]).toBeCloseTo(10)
  })

  test('lines run straight or at 45 degrees', () => {
    for (const { points } of [...LIVE, ...QUIET])
      points.slice(1).forEach(([x, y], i) => {
        const [px, py] = points[i] as readonly [number, number]
        const [dx, dy] = [Math.abs(x - px), Math.abs(y - py)]
        expect(Math.min(dx, dy, Math.abs(dx - dy))).toBeCloseTo(0)
      })
  })

  test('lines to the card end behind it', () => {
    for (const { points } of LIVE) {
      const [x, y] = points[points.length - 1] as readonly [number, number]
      expect(x).toBe(WIDTH / 2)
      expect(Math.abs(y - HEIGHT / 2)).toBeLessThanOrEqual(84.01)
    }
  })
})
