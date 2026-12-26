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
const xy = (p: Point) => `${round(p.x)} ${round(p.y)}`

/** The path as SVG writes it, with round corners. `by`: moved to its right
 * side by so much, with the same distance all around the corners. `narrow`:
 * at its start and end, only that part of it, with a soft bend. */
export function pathOf(points: Point[], by = 0, narrow: [number, number] = [1, 1]): string {
  const path = straight(points)
  const moved = by === 0 ? path : beside(path, by)
  /** From the end of a path to where it is as far aside as it should be. */
  const soft = (way: Point[], aside: Point[], part: number): [end: Point, near: Point, other: Point, on: Point] | null => {
    const [a, b, c] = way
    const [from, to] = aside
    if (part === 1 || by === 0 || !a || !b || !from || !to) return null
    const long = Math.min(ROUND, far(a, b) - (c ? Math.min(ROUND, far(a, b), roundness([a, b], [b, c])) : 0))
    if (long <= 1) return null
    const end = { x: a.x + (from.x - a.x) * part, y: a.y + (from.y - a.y) * part }
    const half = long / 2
    const near = along([end, { x: end.x + to.x - from.x, y: end.y + to.y - from.y }], half)
    const other = along([from, to], half)
    return [end, near, other, along([from, to], long)]
  }
  const first = soft(path, moved, narrow[0])
  const last = soft([...path].reverse(), [...moved].reverse(), narrow[1])
  return moved
    .map((p, i) => {
      const [a, b, c] = [path[i - 1], path[i], path[i + 1]]
      const [from, to] = [moved[i - 1], moved[i + 1]]
      if (i === 0 && first) return `M${xy(first[0])}C${first.slice(1).map(xy).join(' ')}`
      if (i > 0 && !to && last) return `L${xy(last[3])}C${[last[2], last[1], last[0]].map(xy).join(' ')}`
      if (!a || !b || !c || !from || !to) return `${i === 0 ? 'M' : 'L'}${xy(p)}`
      const right = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > 0
      const r = Math.min(ROUND, part(path, i - 1), part(path, i)) + (right ? -by : by)
      if (r <= 0) return `L${xy(p)}`
      const [start, end] = [along([p, from], r), along([p, to], r)]
      return `L${xy(start)}A${round(r)} ${round(r)} 0 0 ${right ? 1 : 0} ${xy(end)}`
    })
    .join('')
}
