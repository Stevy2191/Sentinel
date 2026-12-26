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
  /** What each color has of the traffic, the most important one last. */
  mix: Array<Rates & { tone: LineLook['tone'] }>
  /** How wide it may get before it touches the next line. */
  room: number
  /** How wide its rows are apart at its start and end, 1 for as anywhere. */
  narrow: [number, number]
}

export interface FlowLine {
  path: Point[]
  /** Lines with the same number share a part of the way. */
  trunk: number | null
  tone: LineLook['tone']
  /** Null: nothing moves on it. */
  rates: Rates | null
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
interface Part extends Omit<Flow, 'narrow'> {
  users: number[]
  /** The more lines go over it, the higher: they leave from under it. */
  weight: number
}

/** The path of a part, so that lines curve out of a trunk: a turning line
 * begins a bit earlier, on the trunk, and a trunk that ends there leaves the
 * corner to those that go on. `narrow`: a trunk with more rows than what goes
 * on from it gets as narrow as that at its end. */
function curved(part: Part, all: Part[], rows: (p: Part) => number): Pick<Flow, 'path' | 'narrow'> {
  const end = (path: Point[]): [path: Point[], narrow: number] => {
    const [at, on] = path
    if (!at || !on) return [path, 1]
    /** Those that meet here and share a line with it, from here on. */
    const met = all.flatMap((other) => {
      if (other === part || rows(other) === 0 || !other.users.some((n) => part.users.includes(n))) return []
      const from = [other.path, [...other.path].reverse()].find(([p]) => p && same(p, at))
      return from?.[1] ? [{ weight: other.weight, path: from, rows: rows(other), ahead: (from[1].x === at.x) === (on.x === at.x) }] : []
    })
    const trunk = met.filter((m) => m.weight > part.weight).sort((a, b) => b.weight - a.weight)[0]
    if (trunk) return [trunk.ahead ? path : [along(trunk.path, roundness([...trunk.path].reverse(), path)), ...path], 1]
    if (met.length === 0) return [path, 1]
    const ahead = met.filter((m) => m.ahead)
    const [mine, next] = [rows(part), Math.max(...(ahead.length > 0 ? ahead : met).map((m) => m.rows))]
    const narrow = next < mine ? (next - 1) / (mine - 1) : 1
    if (ahead.length > 0) return [path, narrow]
    const first = along(path, Math.min(...met.map((m) => roundness([...path].reverse(), m.path))))
    return [same(first, on) ? path.slice(1) : [first, ...path.slice(1)], narrow]
  }
  const [begun, first] = end(part.path)
  const [ended, last] = end([...begun].reverse())
  return { path: ended.reverse(), narrow: [first, last] }
}

const worst = ({ mix }: Pick<Flow, 'mix'>) => ORDER.indexOf(mix[mix.length - 1]?.tone ?? 'muted')

/** What moves where. Where lines share the way, their traffic adds up. */
export function flowsOf(lines: FlowLine[]): Flow[] {
  const trunks = new Map<string, FlowLine[]>()
  lines.forEach((l, i) => {
    if (l.path.length < 2) return
    const key = l.trunk === null ? `line ${i}` : `trunk ${l.trunk}`
    trunks.set(key, [...(trunks.get(key) ?? []), l])
  })
  const parts: Array<Flow & Part> = []
  const room = roomBeside(lines)
  for (const own of trunks.values()) {
    const here: Part[] = []
    const corners = own.length > 1 ? own.flatMap((l) => l.path) : []
    const paths = own.map((l) => split(l.path, corners))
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
    paths.forEach((path) => {
      let part: Point[] = []
      let who = ''
      const end = () => {
        const [a, b] = part
        if (!a || !b) return
        const [first, turned] = piece(a, b)
        let [forward, back] = [0, 0]
        const colors = new Map<LineLook['tone'], Rates>()
        const using = users.get(first) ?? new Map<number, boolean>()
        for (const [n, other] of using) {
          const l = own[n]
          if (!l?.rates) continue
          const [there, here] = other === turned ? [l.rates.forward, l.rates.back] : [l.rates.back, l.rates.forward]
          forward += there
          back += here
          const sum = colors.get(l.tone)
          colors.set(l.tone, { forward: (sum?.forward ?? 0) + there, back: (sum?.back ?? 0) + here })
        }
        const mix = ORDER.flatMap((tone) => (colors.has(tone) ? [{ tone, ...(colors.get(tone) as Rates) }] : []))
        here.push({ key: first, path: straight(part), forward, back, mix, users: [...using.keys()], weight: using.size, room: room(part) })
      }
      for (let n = 1; n < path.length; n++) {
        const [from, to] = [path[n - 1] as Point, path[n] as Point]
        const [key] = piece(from, to)
        const all = done.has(key) ? '' : [...(users.get(key)?.keys() ?? [])].join()
        done.add(key)
        if (all !== who) {
          end()
          part = []
          who = all
        }
        if (all) part = part.length > 0 ? [...part, to] : [from, to]
      }
      end()
    })
    const rows = new Map(here.map((p) => [p, rowsOf(p).forward + rowsOf(p).back]))
    for (const p of here) if (rows.get(p)) parts.push({ ...p, ...curved(p, here, (other) => rows.get(other) ?? 0) })
  }
  return parts.sort((a, b) => a.weight - b.weight || worst(a) - worst(b))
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

/** Which places of a row have a dot: from one in eight to nearly all. */
const litOf = (bps: number) =>
  ORDERED.slice(0, Math.round(SLOTS * (0.12 + 0.8 * strength(bps)))).sort((a, b) => a - b)

export interface Dots {
  /** Dots and gaps, as a dash pattern. */
  dash: number[]
  /** Where its first dot is. */
  at: number
}

/** The dots of a row, one pattern for each color: a color has as much of them
 * as it has of the traffic, and at least one, so that it can be seen. */
export function dotsOf(bps: number, shares: number[]): Dots[] {
  const lit = litOf(bps)
  const all = shares.reduce((sum, s) => sum + s, 0)
  const wants = shares.map((s) => (s > 0 ? Math.max(1 / lit.length, s / all) : 0))
  const total = wants.reduce((sum, w) => sum + w, 0)
  const own = shares.map((): number[] => [])
  // Each dot goes to the color that is furthest behind, so that they mix.
  lit.forEach((slot, n) => {
    let next = 0
    wants.forEach((w, i) => {
      const behind = (k: number, want: number) => ((n + 1) * want) / total - (own[k]?.length ?? 0)
      if (behind(i, w) > behind(next, wants[next] ?? 0)) next = i
    })
    own[next]?.push(slot)
  })
  return own.map((slots) => ({ at: (slots[0] ?? 0) * PITCH, dash: slots.flatMap((at, i) => [DOT, ((slots[i + 1] ?? SLOTS + (slots[0] ?? 0)) - at) * PITCH - DOT]) }))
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
