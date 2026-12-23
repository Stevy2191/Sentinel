export type Point = readonly [x: number, y: number]

/** One line of the drawing, listed in the direction its signal travels. */
export interface Trace {
  points: Point[]
  /** Rings drawn at ends that stop inside the drawing. */
  pads: Point[]
}

/** Size of the drawing. It is scaled to cover the window, so the middle is always behind the card. */
export const WIDTH = 1600
export const HEIGHT = 1000
const GAP = 12

/** The same path moved sideways by `by`, keeping parallel lines evenly spaced around bends. */
export function offset(points: readonly Point[], by: number): Point[] {
  const normals = points.slice(1).map(([x, y], i): Point => {
    const [px, py] = points[i] as Point
    const length = Math.hypot(x - px, y - py)
    return [-(y - py) / length, (x - px) / length]
  })
  return points.map(([x, y], i) => {
    const a = (normals[i - 1] ?? normals[i]) as Point
    const b = (normals[i] ?? normals[i - 1]) as Point
    const scale = by / (1 + a[0] * b[0] + a[1] * b[1])
    return [x + (a[0] + b[0]) * scale, y + (a[1] + b[1]) * scale]
  })
}

/**
 * Parallel lines along one path. `starts` has one entry per line: how far
 * along the first stretch it begins, with a ring; 0 begins off the screen.
 */
function bundle(path: readonly Point[], starts: number[]): Trace[] {
  return starts.map((start, lane) => {
    const points = offset(path, lane * GAP)
    if (start === 0) return { points, pads: [] }
    const [[x, y], [nx, ny]] = points as [Point, Point]
    const part = start / Math.hypot(nx - x, ny - y)
    const pad: Point = [x + (nx - x) * part, y + (ny - y) * part]
    return { points: [pad, ...points.slice(1)], pads: [pad] }
  })
}

const loose = (...points: Point[]): Trace => ({ points, pads: [points[0], points[points.length - 1]] as Point[] })

/**
 * Lines that run from the edges to the card, as if everything reports to it.
 * They arrive within 84 of the middle, so even a small card covers their ends.
 */
export const LIVE: Trace[] = [
  ...bundle([[-20, 150], [300, 150], [566, 416], [800, 416]], [0, 130, 0, 210]),
  ...bundle([[-20, 720], [190, 720], [428, 482], [800, 482]], [90, 0, 0]),
  ...bundle([[150, 1020], [150, 900], [490, 560], [800, 560]], [0, 60, 0]),
  ...bundle([[1330, -20], [1330, 170], [1060, 440], [800, 440]], [0, 90, 0]),
  ...bundle([[1620, 330], [1430, 330], [1254, 506], [800, 506]], [0, 0, 110, 0]),
  ...bundle([[1620, 850], [1380, 850], [1114, 584], [800, 584]], [140, 0, 0]),
]

/** Short lines that only fill the corners. */
export const QUIET: Trace[] = [
  loose([430, -20], [430, 90], [520, 180], [600, 180]),
  loose([446, -20], [446, 83], [527, 164], [570, 164]),
  loose([-20, 400], [120, 400], [200, 480], [280, 480]),
  loose([-20, 416], [113, 416], [193, 496], [240, 496]),
  loose([1470, -20], [1470, 120], [1540, 190], [1620, 190]),
  loose([1486, -20], [1486, 113], [1547, 174], [1620, 174]),
  loose([1620, 640], [1500, 640], [1430, 570], [1370, 570]),
  loose([1180, 1020], [1180, 900], [1090, 810], [1040, 810]),
  loose([1196, 1020], [1196, 893], [1140, 837]),
  loose([460, 1020], [460, 880], [530, 810], [580, 810]),
]

export const toPath = (points: readonly Point[]) => points.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join('')

/** Which lines carry a signal, and when: seconds into the cycle, so only a few move at once. */
export const SIGNALS: { trace: Trace; delay: number; ember: boolean }[] = [0, 8, 13, 5, 15, 10, 2, 12, 7, 17].map((line, i) => ({
  trace: LIVE[line] as Trace,
  delay: i * 1.6,
  ember: i % 5 === 3,
}))
