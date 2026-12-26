import { along, roundness, same, straight } from './bend'
import type { LineLook, Point, Rect } from './map'

/** Traffic both ways, in bits per second. */
export interface Rates {
  /** Along the path of its line, from the first point on. */
  forward: number
  back: number
}

/** A line, or the part that several share, with all the traffic on it. */
export interface Flow extends Rates {
  /** The same as long as the drawing is. */
  key: string
  path: Point[]
  tone: LineLook['tone']
  /** How wide it may get before it touches the next line. */
  room: number
}

export interface FlowLine {
  path: Point[]
  /** Lines with the same number share a part of the way. */
  trunk: number | null
  tone: LineLook['tone']
  /** Null: nothing moves on it. */
  rates: Rates | null
  /** Up to this point of its path the line is a shared one, which stays gray:
   * it is not that of one site. */
  gray?: number
}

const ORDER: Array<LineLook['tone']> = ['muted', 'drawn', 'ok', 'warn', 'unkn', 'crit']
/** Rows of dots, and from one dot to the next. */
export const PITCH = 3
const DOT = 2
const MOST_ROWS = 4

const between = (p: Point, a: Point, b: Point) => !same(p, a) && !same(p, b) && (a.x === b.x ? p.x === a.x && p.y > Math.min(a.y, b.y) && p.y < Math.max(a.y, b.y) : p.y === a.y && p.x > Math.min(a.x, b.x) && p.x < Math.max(a.x, b.x))

/** The path with a corner wherever another line of the trunk turns or ends. */
function split(path: Point[], corners: Point[]): Point[] {
  return path.flatMap((p, i) => {
    const next = path[i + 1]
    if (!next) return [p]
    const on = corners.filter((c) => between(c, p, next)).sort((a, b) => Math.abs(a.x - p.x) + Math.abs(a.y - p.y) - Math.abs(b.x - p.x) - Math.abs(b.y - p.y))
    return [p, ...on].filter((c, n, all) => n === 0 || !same(c, all[n - 1] as Point))
  })
}

/** A part of a trunk that the same lines go over. */
interface Part extends Omit<Flow, 'room'> {
  users: number[]
  /** The more lines go over it, the higher: they leave from under it. */
  weight: number
}

/** The path of a part, so that lines curve out of a trunk: a turning line
 * begins a bit earlier, on the trunk, and a trunk that ends there leaves the
 * corner to those that go on. */
function curved(part: Part, all: Part[]): Point[] {
  const end = (path: Point[]): Point[] => {
    const [at, on] = path
    if (!at || !on) return path
    /** Those that meet here and share a line with it, from here on. */
    const met = all.flatMap((other) => {
      if (other === part || !other.users.some((n) => part.users.includes(n))) return []
      const from = [other.path, [...other.path].reverse()].find(([p]) => p && same(p, at))
      return from?.[1] ? [{ weight: other.weight, path: from, ahead: (from[1].x === at.x) === (on.x === at.x) }] : []
    })
    const trunk = met.filter((m) => m.weight > part.weight).sort((a, b) => b.weight - a.weight)[0]
    if (trunk) return trunk.ahead ? path : [along(trunk.path, roundness([...trunk.path].reverse(), path)), ...path]
    if (met.length === 0 || met.some((m) => m.ahead)) return path
    const first = along(path, Math.min(...met.map((m) => roundness([...path].reverse(), m.path))))
    return same(first, on) ? path.slice(1) : [first, ...path.slice(1)]
  }
  return end(end(part.path).reverse()).reverse()
}

/** What moves where. Where lines share the way, their traffic adds up. */
export function flowsOf(lines: FlowLine[]): Flow[] {
  const trunks = new Map<string, FlowLine[]>()
  lines.forEach((l, i) => {
    if (l.path.length < 2) return
    const key = l.trunk === null ? `line ${i}` : `trunk ${l.trunk}`
    trunks.set(key, [...(trunks.get(key) ?? []), l])
  })
  const parts: Array<Part & Flow> = []
  const room = roomBeside(lines)
  for (const own of trunks.values()) {
    const here: Part[] = []
    const corners = own.length > 1 ? own.flatMap((l) => l.path) : []
    const paths = own.map((l) => split(l.path, corners))
    /** Up to where each is gray. */
    const grays = paths.map((path, i) => {
      const until = own[i]?.path[own[i].gray ?? 0]
      return until ? path.findIndex((p) => same(p, until)) : 0
    })
    /** Who uses each piece, and which way. */
    const users = new Map<string, Map<number, boolean>>()
    const piece = (a: Point, b: Point): [key: string, turned: boolean] => (a.x < b.x || (a.x === b.x && a.y < b.y) ? [`${a.x} ${a.y} ${b.x} ${b.y}`, false] : [`${b.x} ${b.y} ${a.x} ${a.y}`, true])
    paths.forEach((path, i) => {
      for (let n = 1; n < path.length; n++) {
        const [key, turned] = piece(path[n - 1] as Point, path[n] as Point)
        users.set(key, (users.get(key) ?? new Map<number, boolean>()).set(i, turned))
      }
    })
    const done = new Set<string>()
    paths.forEach((path, i) => {
      let part: Point[] = []
      let who = ''
      let gray = false
      const end = () => {
        const [a, b] = part
        if (!a || !b) return
        const [first, turned] = piece(a, b)
        let [forward, back] = [0, 0]
        let tone: LineLook['tone'] = 'muted'
        const using = users.get(first) ?? new Map<number, boolean>()
        for (const [n, other] of using) {
          const l = own[n]
          if (!l?.rates) continue
          forward += other === turned ? l.rates.forward : l.rates.back
          back += other === turned ? l.rates.back : l.rates.forward
          if (!gray && ORDER.indexOf(l.tone) > ORDER.indexOf(tone)) tone = l.tone
        }
        here.push({ key: first, path: straight(part), forward, back, tone, users: [...using.keys()], weight: 2 * using.size + (gray ? 1 : 0) })
      }
      for (let n = 1; n < path.length; n++) {
        const [from, to] = [path[n - 1] as Point, path[n] as Point]
        const [key] = piece(from, to)
        const shared = n <= (grays[i] ?? 0)
        const all = done.has(key) ? '' : `${[...(users.get(key)?.keys() ?? [])].join()}${shared ? ' gray' : ''}`
        done.add(key)
        if (all !== who) {
          end()
          part = []
          who = all
          gray = shared
        }
        if (all) part = part.length > 0 ? [...part, to] : [from, to]
      }
      end()
    })
    for (const p of here) if (p.forward + p.back > 0) parts.push({ ...p, room: room(p.path), path: curved(p, here) })
  }
  return parts.sort((a, b) => a.weight - b.weight || ORDER.indexOf(a.tone) - ORDER.indexOf(b.tone))
}

/** How far it is from a path to the nearest line that runs beside it. */
function roomBeside(lines: FlowLine[]) {
  /** By the way it runs and where: from, to. */
  const all: Record<'x' | 'y', Map<number, Array<[number, number]>>> = { x: new Map(), y: new Map() }
  const parts = (path: Point[], each: (way: 'x' | 'y', at: number, from: number, to: number) => void) =>
    path.slice(1).forEach((b, i) => {
      const a = path[i] as Point
      if (a.x === b.x) each('y', a.x, Math.min(a.y, b.y), Math.max(a.y, b.y))
      else each('x', a.y, Math.min(a.x, b.x), Math.max(a.x, b.x))
    })
  for (const l of lines) parts(l.path, (way, at, from, to) => void all[way].set(at, [...(all[way].get(at) ?? []), [from, to]]))
  return (path: Point[]) => {
    let room = MOST_ROWS * PITCH
    parts(path, (way, at, from, to) => {
      for (let far = 1; far < room; far++) {
        if ([at - far, at + far].some((n) => all[way].get(n)?.some(([a, b]) => a < to && b > from))) room = far
      }
    })
    return room
  }
}

/** 0 for nothing, 1 for 10 Gb/s and more. Ten times the traffic is always the
 * same step, so that both a home line and a data center show a difference. */
export const strength = (bps: number) => (bps < 1 ? 0 : Math.min(1, Math.max(0.04, (Math.log10(bps) - 3) / 7)))

/** Units per second. */
export const speedOf = (bps: number) => 6 + 84 * strength(bps) ** 1.5

/** Rows of dots each way: the busier it is, the wider. */
export function rowsOf(f: Pick<Flow, 'forward' | 'back' | 'room'>): { forward: number; back: number } {
  const wanted = (bps: number) => (bps < 1 ? 0 : strength(bps) < 0.6 ? 1 : 2)
  const [forward, back] = [wanted(f.forward), wanted(f.back)]
  if ((forward + back) * PITCH <= f.room) return { forward, back }
  return { forward: Math.min(1, forward), back: Math.min(1, back) }
}

/** The places of a row, in the order in which they get a dot. Two Fibonacci
 * numbers: however many there are, the dots are spread evenly. */
const SLOTS = 55
const ORDERED = Array.from({ length: SLOTS }, (_, i) => (i * 34) % SLOTS)
export const PERIOD = SLOTS * PITCH

/** Dots and gaps, as a dash pattern: how many dots, from one in eight to
 * nearly all. */
export function dashes(bps: number): number[] {
  const count = Math.round(SLOTS * (0.12 + 0.8 * strength(bps)))
  const lit = ORDERED.slice(0, count).sort((a, b) => a - b)
  return lit.flatMap((at, i) => [DOT, ((lit[i + 1] ?? SLOTS + (lit[0] ?? 0)) - at) * PITCH - DOT])
}

/** 361 Mb/s as "361M". */
export function shortRate(bps: number): string {
  if (bps < 1) return '0'
  if (bps < 1000) return '<1k'
  const [n, unit] = bps >= 1e9 ? [bps / 1e9, 'G'] : bps >= 1e6 ? [bps / 1e6, 'M'] : [bps / 1e3, 'k']
  return `${n < 9.95 ? Math.round(n * 10) / 10 : Math.round(n)}${unit}`
}

/** "↓3.9M ↑361M": how much goes to the lower box and how much to the upper,
 * or right and left when they stand side by side. `forward` is from `a`. */
export function rateWords({ forward, back }: Rates, a: Rect, b: Rect): string {
  const beside = a.y < b.y + b.h && b.y < a.y + a.h
  const onward = beside ? a.x < b.x : a.y < b.y
  const [there, here] = onward ? [forward, back] : [back, forward]
  return beside ? `→${shortRate(there)} ←${shortRate(here)}` : `↓${shortRate(there)} ↑${shortRate(here)}`
}
