import { describe, expect, it } from 'vitest'
import { RADIUS, around, onWorld, pair, spots, tilesFor, type Pin, type Spot } from './geo'
import type { Rect } from './map'

const SIZE = { w: 800, h: 500 }
const pin = (id: number, x: number, y: number, tone: Pin['tone'] = 'ok', name = `Site ${id}`): Pin => ({ id, name, x, y, tone })

describe('places on the world', () => {
  it('puts them where map servers do', () => {
    expect(onWorld(0, 0)).toEqual({ x: 128, y: 128 })
    expect(onWorld(0, -180).x).toBe(0)
    // The picture that every map server has for the middle of Austin.
    const at = onWorld(30.2672, -97.7431)
    expect([Math.floor((at.x / 256) * 2 ** 14), Math.floor((at.y / 256) * 2 ** 14)]).toEqual([3743, 6745])
    expect(onWorld(90, 0).y).toBeCloseTo(0, 2)
  })

  it('finds the box around them', () => {
    expect(around([{ x: 1, y: 5 }, { x: 4, y: 2 }])).toEqual({ x: 1, y: 2, w: 3, h: 3 })
  })
})

describe('the background', () => {
  const url = 'https://maps.example.org/{z}/{x}/{y}.png'
  it('fills the box without gaps', () => {
    for (const scale of [16, 23.7, 1000.3, 2 ** 19]) {
      const at = { x: -60.4 * scale, y: -100.2 * scale }
      const tiles = tilesFor(url, SIZE, at, scale)
      expect(Math.min(...tiles.map((t) => t.x))).toBeLessThanOrEqual(0)
      expect(Math.max(...tiles.map((t) => t.x + t.w))).toBeGreaterThanOrEqual(SIZE.w)
      expect(Math.max(...tiles.map((t) => t.y + t.h))).toBeGreaterThanOrEqual(SIZE.h)
      const area = tiles.reduce((sum, t) => sum + t.w * t.h, 0)
      const box = around(tiles.flatMap((t) => [t, { x: t.x + t.w, y: t.y + t.h }]))
      expect(area).toBe(box.w * box.h)
      expect(tiles.length).toBeLessThan(40)
    }
  })
  it('asks for nothing outside the world', () => {
    expect(tilesFor(url, SIZE, { x: 200, y: 100 }, 1).map((t) => t.url)).toEqual(['https://maps.example.org/0/0/0.png'])
  })
})

describe('spots', () => {
  const meets = (a: Rect, b: Rect) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
  it('puts close sites together, the worst first', () => {
    const [one, two] = spots([pin(1, 100, 100), pin(2, 110, 104, 'crit'), pin(3, 300, 100)], SIZE)
    expect(one?.pins.map((p) => p.id)).toEqual([2, 1])
    expect(one?.label).toBe('2 sites')
    expect(two?.label).toBe('Site 3')
  })
  it('never covers anything, with any number of sites', () => {
    let seed = 7
    const next = () => (seed = (seed * 48271) % 2147483647) / 2147483647
    for (let round = 0; round < 60; round++) {
      const pins = Array.from({ length: 5 + round * 2 }, (_, i) => pin(i, next() * SIZE.w, next() * SIZE.h, next() < 0.2 ? 'crit' : 'ok', 'Building '.slice(0, 2 + (i % 8)) + i))
      const all: Spot[] = spots(pins, SIZE)
      expect(all.flatMap((s) => s.pins)).toHaveLength(pins.length)
      const labels = all.flatMap((s) => s.text ?? [])
      for (const [i, a] of all.entries()) for (const b of all.slice(i + 1)) expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(2 * RADIUS)
      for (const [i, a] of labels.entries()) {
        for (const b of labels.slice(i + 1)) expect(meets(a, b)).toBe(false)
        for (const s of all) expect(meets(a, { x: s.x - RADIUS, y: s.y - RADIUS, w: 2 * RADIUS, h: 2 * RADIUS })).toBe(false)
      }
    }
  })
})

it('reads both numbers of a copied position', () => {
  expect(pair('30.1669, -96.3977')).toEqual(['30.1669', '-96.3977'])
  expect(pair('(30.1669° , -96.3977°)')).toEqual(['30.1669', '-96.3977'])
  expect(pair('30.1669')).toBeNull()
  expect(pair('30,1669, 5')).toBeNull()
})
