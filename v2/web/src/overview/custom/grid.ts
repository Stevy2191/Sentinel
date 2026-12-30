// Where the boxes of a page go. They never lie on each other, and there is no
// empty row above a box: what is moved pushes the others down, and everything
// then moves up as far as it can.

import { COLUMNS, TALLEST, type PageBox } from './boxes'

type Place = Pick<PageBox, 'x' | 'y' | 'w' | 'h'>

const meet = (a: Place, b: Place) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h

const between = (n: number, low: number, high: number) => Math.max(low, Math.min(n, high))

/** Smallest size of a box. */
export const LEAST = { w: 2, h: 2 }

/** The order of the grid: by row, then by column. */
export const inOrder = <T extends Place>(boxes: T[]) => [...boxes].sort((a, b) => a.y - b.y || a.x - b.x)

/** Everything as far up as it goes. The result has the order of `boxes`. */
export function settle(boxes: PageBox[], first?: PageBox): PageBox[] {
  const placed = new Map<PageBox, PageBox>()
  // In the same row, the one that was moved goes first.
  const order = [...boxes].sort((a, b) => a.y - b.y || Number(b === first) - Number(a === first) || a.x - b.x)
  for (const box of order) {
    const free = (y: number) => ![...placed.values()].some((p) => meet(p, { ...box, y }))
    let y = box.y
    while (!free(y)) y++
    while (y > 0 && free(y - 1)) y--
    placed.set(box, { ...box, y })
  }
  return boxes.map((b) => placed.get(b) ?? b)
}

/** Moves the box at `at` there, and makes room for it. */
export function move(boxes: PageBox[], at: number, to: { x: number; y: number }): PageBox[] {
  const old = boxes[at]
  if (!old) return boxes
  const box = { ...old, x: between(to.x, 0, COLUMNS - old.w), y: Math.max(0, to.y) }
  // One that is moved past the middle of another changes places with it:
  // down, that one would only be pushed on; up, this one would only be
  // pushed back.
  const rest = boxes.map((b, i) => {
    if (i === at) return box
    const passed = box.y > old.y && meet(box, b) && b.y >= old.y + old.h && box.y + box.h >= b.y + b.h / 2
    return passed ? { ...b, y: Math.max(0, box.y - b.h) } : b
  })
  if (box.y < old.y) box.y = Math.min(box.y, ...boxes.filter((b) => b !== old && meet(box, b) && b.y + b.h <= old.y && box.y <= b.y + b.h / 2).map((b) => b.y))
  return settle(rest, box)
}

/** One step with an arrow key: as far as it takes to change something. */
export function nudge(boxes: PageBox[], at: number, dx: number, dy: number): PageBox[] {
  const box = boxes[at]
  if (!box) return boxes
  for (let n = 1; n <= Math.max(COLUMNS, rows(boxes)); n++) {
    const next = move(boxes, at, { x: box.x + n * dx, y: box.y + n * dy })
    if (next.some((b, i) => b.x !== boxes[i]?.x || b.y !== boxes[i]?.y)) return next
  }
  return boxes
}

/** Gives the box at `at` that size, within the page. */
export function resize(boxes: PageBox[], at: number, to: { w: number; h: number }): PageBox[] {
  const old = boxes[at]
  if (!old) return boxes
  const box = { ...old, w: between(to.w, LEAST.w, COLUMNS - old.x), h: between(to.h, LEAST.h, TALLEST) }
  return settle(
    boxes.map((b, i) => (i === at ? box : b)),
    box,
  )
}

/** The first place that is free for a box of that size. */
export function freePlace(boxes: PageBox[], w: number, h: number): { x: number; y: number } {
  const end = rows(boxes)
  for (let y = 0; y < end; y++) {
    for (let x = 0; x + w <= COLUMNS; x++) {
      if (!boxes.some((b) => meet(b, { x, y, w, h }))) return { x, y }
    }
  }
  return { x: 0, y: end }
}

/** How many rows the page has. */
export const rows = (boxes: Place[]) => boxes.reduce((n, b) => Math.max(n, b.y + b.h), 0)
