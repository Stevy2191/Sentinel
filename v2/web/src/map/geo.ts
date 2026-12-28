import type { Tone } from '../status/states'
import type { Point, Rect } from './map'

/** The background of the geographic map: square pictures of another server. */
export interface Tiles {
  /** With `{z}`, `{x}` and `{y}`. */
  url: string
  credit: string
  credit_url: string | null
}

/** The whole world is a square this wide, as every map server draws it. */
const WORLD = 256
/** Closer than this, map servers have no pictures. */
export const CLOSEST = 2 ** 19
/** The latitude where that square ends. */
const EDGE = 85.0511

/** Where a place is on the square world. */
export function onWorld(latitude: number, longitude: number): Point {
  const lat = (Math.max(-EDGE, Math.min(EDGE, latitude)) * Math.PI) / 180
  return { x: ((longitude + 180) / 360) * WORLD, y: ((1 - Math.asinh(Math.tan(lat)) / Math.PI) / 2) * WORLD }
}

/** The smallest box with all of them. */
export function around(points: Point[]): Rect {
  const [xs, ys] = [points.map((p) => p.x), points.map((p) => p.y)]
  const [x, y] = [Math.min(...xs), Math.min(...ys)]
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y }
}

export interface Tile extends Rect {
  url: string
}

/** The pictures that fill a box of `size`, with the corner of the world at
 * `at`. Their edges are whole pixels, so that no gap shows between them. */
export function tilesFor(template: string, size: { w: number; h: number }, at: Point, scale: number): Tile[] {
  const z = Math.max(0, Math.min(19, Math.round(Math.log2(scale))))
  const n = 2 ** z
  const side = (WORLD * scale) / n
  const edge = (start: number, i: number) => Math.round(start + i * side)
  const range = (start: number, length: number): number[] => {
    const first = Math.max(0, Math.floor(-start / side))
    const last = Math.min(n - 1, Math.floor((length - start) / side))
    return Array.from({ length: Math.max(0, last - first + 1) }, (_, i) => first + i)
  }
  return range(at.y, size.h).flatMap((y) =>
    range(at.x, size.w).map((x) => ({
      url: template.replaceAll('{z}', String(z)).replaceAll('{x}', String(x)).replaceAll('{y}', String(y)),
      x: edge(at.x, x),
      y: edge(at.y, y),
      w: edge(at.x, x + 1) - edge(at.x, x),
      h: edge(at.y, y + 1) - edge(at.y, y),
    })),
  )
}

/** A site on the picture. */
export interface Pin extends Point {
  id: number
  name: string
  tone: Tone
}

/** Sites that stand too close to tell apart are one spot. */
export interface Spot extends Point {
  /** The one that needs a look the most comes first. */
  pins: Pin[]
  label: string
  /** Where the label fits, if anywhere. */
  text: Rect | null
}

/** Half a spot, and the room around it. */
export const RADIUS = 12
const NEAR = 2 * RADIUS + 4
const LABEL = { h: 20, letter: 7, pad: 12, gap: 4 }
const WORST: Tone[] = ['crit', 'unkn', 'warn', 'ok', 'muted']

const meets = (a: Rect, b: Rect) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h

/** Spots that never cover each other, and labels that cover nothing: one
 * without room is left out, and shows when you point at its spot. */
export function spots(pins: Pin[], size: { w: number; h: number }): Spot[] {
  const sorted = [...pins].sort((a, b) => WORST.indexOf(a.tone) - WORST.indexOf(b.tone) || a.name.localeCompare(b.name, 'en', { numeric: true }))
  const found: Spot[] = []
  for (const p of sorted) {
    const near = found.find((s) => Math.hypot(s.x - p.x, s.y - p.y) < NEAR)
    if (near) near.pins.push(p)
    else found.push({ x: p.x, y: p.y, pins: [p], label: p.name, text: null })
  }
  const taken: Rect[] = found.map((s) => ({ x: s.x - RADIUS, y: s.y - RADIUS, w: 2 * RADIUS, h: 2 * RADIUS }))
  for (const s of found) {
    if (s.pins.length > 1) s.label = `${s.pins.length} sites`
    const w = s.label.length * LABEL.letter + LABEL.pad
    const out = RADIUS + LABEL.gap
    const sides: Point[] = [
      { x: s.x + out, y: s.y - LABEL.h / 2 },
      { x: s.x - out - w, y: s.y - LABEL.h / 2 },
      { x: s.x - w / 2, y: s.y + out },
      { x: s.x - w / 2, y: s.y - out - LABEL.h },
    ]
    const at = sides
      .map((p) => ({ ...p, w, h: LABEL.h }))
      .find((r) => r.x >= 0 && r.y >= 0 && r.x + r.w <= size.w && r.y + r.h <= size.h && !taken.some((t) => meets(t, r)))
    if (at) {
      s.text = at
      taken.push(at)
    }
  }
  return found
}

/** "30.1669, -96.3977", as other maps copy it: both numbers at once. */
export function pair(text: string): [string, string] | null {
  const m = /^\s*\(?\s*(-?\d+(?:\.\d+)?)\s*°?\s*,\s*(-?\d+(?:\.\d+)?)\s*°?\s*\)?\s*$/.exec(text)
  return m?.[1] !== undefined && m[2] !== undefined ? [m[1], m[2]] : null
}
