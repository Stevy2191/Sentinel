import type { Point } from './map'

/** How round a corner is, where there is room for it. */
const ROUND = 16

export const same = (a: Point, b: Point) => a.x === b.x && a.y === b.y
const far = (a: Point, b: Point) => Math.hypot(b.x - a.x, b.y - a.y)

/** Straight on needs no corner. */
export const straight = (path: Point[]) =>
  path.filter((p, i) => {
    const [a, b] = [path[i - 1], path[i + 1]]
    return !a || !b || !((a.x === p.x && p.x === b.x) || (a.y === p.y && p.y === b.y))
  })

/** What a corner may use of the piece between two points. Two corners share
 * the piece between them. */
const part = (path: Point[], i: number) => {
  const [a, b] = [path[i], path[i + 1]]
  return a && b ? far(a, b) / (i === 0 || i === path.length - 2 ? 1 : 2) : 0
}

/** How round the corner at the end of one path and the start of the next is. */
export const roundness = (before: Point[], after: Point[]) => Math.min(ROUND, part(before, before.length - 2), part(after, 0))

/** So far from the start of a path, on its first piece. */
export function along(path: Point[], by: number): Point {
  const [a, b] = path as [Point, Point]
  const long = far(a, b) || 1
  return { x: a.x + ((b.x - a.x) / long) * by, y: a.y + ((b.y - a.y) / long) * by }
}

/** The path, moved to its right side by so much. */
export function beside(path: Point[], by: number): Point[] {
  const sides = path.slice(1).map((b, i) => {
    const a = path[i] as Point
    const long = far(a, b) || 1
    return { x: (-(b.y - a.y) / long) * by, y: ((b.x - a.x) / long) * by }
  })
  return path.map((p, i) => {
    const [a, b] = [sides[i - 1], sides[i]]
    // In right angles, both sides together are the corner.
    if (a && b && !same(a, b)) return { x: p.x + a.x + b.x, y: p.y + a.y + b.y }
    const one = b ?? a ?? { x: 0, y: 0 }
    return { x: p.x + one.x, y: p.y + one.y }
  })
}

const round = (n: number) => Math.round(n * 100) / 100

/** The path as SVG writes it, with round corners. `by`: moved to its right
 * side by so much, with the same distance all around the corners. */
export function pathOf(points: Point[], by = 0): string {
  const path = straight(points)
  const moved = by === 0 ? path : beside(path, by)
  return moved
    .map((p, i) => {
      const [a, b, c] = [path[i - 1], path[i], path[i + 1]]
      const [from, to] = [moved[i - 1], moved[i + 1]]
      if (!a || !b || !c || !from || !to) return `${i === 0 ? 'M' : 'L'}${round(p.x)} ${round(p.y)}`
      const right = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > 0
      const r = Math.min(ROUND, part(path, i - 1), part(path, i)) + (right ? -by : by)
      if (r <= 0) return `L${round(p.x)} ${round(p.y)}`
      const [start, end] = [along([p, from], r), along([p, to], r)]
      return `L${round(start.x)} ${round(start.y)}A${round(r)} ${round(r)} 0 0 ${right ? 1 : 0} ${round(end.x)} ${round(end.y)}`
    })
    .join('')
}
