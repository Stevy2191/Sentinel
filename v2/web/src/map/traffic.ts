import { along, roundness } from './bend'
import type { FlowLine, Rates } from './flow'
import { STALE, endsOf, lineLook, waits, type LineLook, type MapLink, type MapView, type NetworkMap, type Point, type Rect } from './map'
import type { SitesMap, Way, looksOf } from './sites'

/** All that goes over these links, seen from one end. Null: nobody knows, or
 * nothing does. `first`: the link starts at that end. */
export function ratesOf(links: MapLink[], now: number, first: (l: MapLink) => boolean): Rates | null {
  const sum = { forward: 0, back: 0 }
  for (const l of links) {
    if (l.line || l.state === 'down' || l.faded || l.read_at === null || now - l.read_at >= STALE) continue
    const [there, here] = first(l) ? [l.forward_bps, l.back_bps] : [l.back_bps, l.forward_bps]
    sum.forward += there ?? 0
    sum.back += here ?? 0
  }
  return sum.forward + sum.back >= 1 ? sum : null
}

/** What is down, not certain, or no cable keeps its dashes. */
const moves = (look: LineLook) => look.dash === null

/** The lines of a map of devices. */
export function flowLines(map: NetworkMap, color: MapView['color']): FlowLine[] {
  const links = new Map(map.links.map((l) => [l.id, l]))
  return map.drawing.lines.map((l) => {
    const own = l.links.flatMap((id) => links.get(id) ?? [])
    const look = lineLook(own, color, map.now)
    const from = map.drawing.nodes[l.from]?.devices ?? []
    const still = !moves(look) || waits(l, own)
    return { path: l.path, trunk: l.trunk, tone: look.tone, rates: still ? null : ratesOf(own, map.now, (x) => from.includes(endsOf(x)[0])) }
  })
}

const touches = (p: Point | undefined, r: Rect | undefined) => p !== undefined && r !== undefined && p.x >= r.x - 1 && p.x <= r.x + r.w + 1 && p.y >= r.y - 1 && p.y <= r.y + r.h + 1

/** The way over the shared lines from one point to another. They form a tree,
 * so there is only one. */
export function alongTrunks(trunks: Point[][], from: Point, to: Point): Point[] | null {
  const on = (p: Point, [a, b]: Point[]) => a !== undefined && b !== undefined && (a.x === b.x ? p.x === a.x && p.y >= Math.min(a.y, b.y) && p.y <= Math.max(a.y, b.y) : p.y === a.y && p.x >= Math.min(a.x, b.x) && p.x <= Math.max(a.x, b.x))
  /** Where two of them meet: each goes one way only. */
  const meet = ([a]: Point[], [c, d]: Point[]): Point => (a && c && d ? (c.x === d.x ? { x: c.x, y: a.y } : { x: a.x, y: c.y }) : from)
  const next = [from]
  const before = new Map<Point[], Point[]>()
  const todo = trunks.filter((t) => on(from, t)).map((trunk) => ({ trunk, path: next }))
  for (const { trunk } of todo) before.set(trunk, next)
  for (let at = todo.shift(); at; at = todo.shift()) {
    if (on(to, at.trunk)) return [...at.path, to]
    for (const t of trunks) {
      if (before.has(t)) continue
      const p = meet(at.trunk, t)
      if (!on(p, at.trunk) || !on(p, t)) continue
      const path = [...at.path, p]
      before.set(t, path)
      todo.push({ trunk: t, path })
    }
  }
  return null
}

/** How a line gets to its site: from the main one over the shared lines, then
 * on its own from `join` on. Null: it shares nothing. */
export interface Route {
  path: Point[]
  join: number
}

export function routesOf(d: SitesMap['drawing']): Array<Route | null> {
  const boxes = new Map(d.boxes.map((b) => [b.site, b.rect]))
  const main = d.main === null ? undefined : boxes.get(d.main)
  const root = d.trunks.flat().find((p) => touches(p, main))
  return d.lines.map((l) => {
    const [first] = l.path
    if (!first || !root || touches(first, boxes.get(l.a)) || touches(first, boxes.get(l.b))) return null
    const shared = alongTrunks(d.trunks, root, first)
    return shared && shared.length > 1 ? { path: [...shared, ...l.path.slice(1)], join: shared.length - 1 } : null
  })
}

/** The shared part of a route, and its own, which curves out of it. */
export function halves({ path, join }: Route): { shared: Point[]; own: Point[] } {
  const [before, after] = [path.slice(0, join + 1), path.slice(join)]
  const back = [...before].reverse()
  const [at, last] = [back[0], back[1]]
  const next = after[1]
  // Straight on, there is no corner.
  if (!at || !last || !next || (last.x === at.x) === (next.x === at.x)) return { shared: before, own: after }
  const leaves = along(back, roundness(before, after))
  return { shared: [...before.slice(0, -1), leaves], own: [leaves, ...after] }
}

/** Both ways between two sites, from the first one on. */
function waysRates(ways: Way[], map: SitesMap, from: number): Rates | null {
  const site = new Map(map.hosts.map((h) => [h.id, h.site_id]))
  const start = new Map(ways.map((w) => [w.link, w.link.id < 0 ? w.circuit?.site_id === from : w.link.a.host_id !== null && site.get(w.link.a.host_id) === from]))
  return ratesOf(ways.map((w) => w.link), map.now, (l) => start.get(l) ?? false)
}

export interface SiteFlows {
  lines: FlowLine[]
  /** Per line of the drawing, from its site `a` on. */
  rates: Array<Rates | null>
  /** From the internet on. */
  internet: Rates | null
}

/** The lines of a map of sites. Those that hang from shared lines go on to
 * the main site there, and add up. */
export function siteFlows(map: SitesMap, looks: ReturnType<typeof looksOf>): SiteFlows {
  const { drawing: d } = map
  const boxes = new Map(d.boxes.map((b) => [b.site, b.rect]))
  const routes = routesOf(d)
  const rates = d.lines.map((l, i) => {
    const look = looks.lines[i]
    return look && moves(look) ? waysRates(look.ways, map, l.a) : null
  })
  const lines = d.lines.map((l, i): FlowLine => {
    const [first, last] = [l.path[0], l.path[l.path.length - 1]]
    const [a, b] = [boxes.get(l.a), boxes.get(l.b)]
    const onward = touches(first, a) || touches(last, b)
    const own = rates[i] ?? null
    const turned = own && !onward ? { forward: own.back, back: own.forward } : own
    const [route, tone] = [routes[i], looks.lines[i]?.tone ?? 'muted']
    return route ? { path: route.path, trunk: 0, tone, rates: turned, gray: route.join } : { path: l.path, trunk: null, tone, rates: turned }
  })
  const internet = looks.internet && moves(looks.internet) ? ratesOf(map.internet, map.now, () => true) : null
  if (d.internet_path.length > 1) {
    const onward = touches(d.internet_path[0], d.internet ?? undefined)
    lines.push({ path: d.internet_path, trunk: null, tone: looks.internet?.tone ?? 'muted', rates: internet && !onward ? { forward: internet.back, back: internet.forward } : internet })
  }
  return { lines, rates, internet }
}
