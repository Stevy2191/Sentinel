import type { Port } from '../devices/ports'

// Where the ports of a device sit on its front, worked out from their names.
// The rules and why: v2/docs/dev/front-panels.md.

/** Ports next to each other, by the numbers printed on the device. */
export interface PortGroup {
  first: number
  last: number
  kind: 'rj45' | 'sfp'
  rows: number
  /** The upper row first, then the lower one; else odd numbers are above. */
  across?: boolean
}

export interface Place {
  port: Port
  number: number
  /** What to write on it: its number, or its name where numbers repeat. */
  text: string
}

export interface Block {
  /** Of a module: `Module 1`. */
  label?: string
  sfp: boolean
  rows: number
  top: Place[]
  bottom: Place[]
}

/** One switch; a stack has several. */
export interface Unit {
  unit: number
  /** `Switch 2` in a stack. */
  label: string
  blocks: Block[]
  /** No two of its own ports have the same number, so groups can be made of them. */
  numbered: boolean
  /** The ports of the switch itself, and those of modules by slot. */
  main: Map<number, Port>
  modules: Map<number, Map<number, Port>>
  /** The realistic drawing that has exactly these ports. */
  drawing?: string
}

export interface PanelDevice {
  model: string | null
  /** What it says of itself (sysDescr). */
  description: string | null
  saved?: PortGroup[]
}

const SLOT_NAME = /(\d+)\/(\d+)\/(\d+)$/
const SFP_WORD = /sfp|\b(10|25|40|100)g\b/i
/** Cisco switches with only module ports: WS-C3850-12S-S, -24XS. */
const SFP_MODEL = /-(12|24|48)X?S(-|$)/i
/** Cisco ports of 10G and more. `Tw` alone is 2.5G copper. */
const FAST_CISCO = /^(Te|Twe|Fo|Hu)\d|^(TenGigabitEthernet|TwentyFiveGigE|FortyGigabitEthernet|HundredGigE)/i

/** Compared without case and extra spaces, as the server does. */
export const modelKey = (model: string) => model.trim().split(/\s+/).join(' ').toUpperCase()

/** UniFi consoles call the port with a 1 on it eth0. */
const countsFromZero = (d: PanelDevice) => d.description?.startsWith('Ubiquiti UniFi ') ?? false

/** The number printed next to a port. */
export function portNumber(p: Port, fromZero = false): number {
  const eth = fromZero && /^eth(\d+)$/.exec(p.name)
  if (eth) return Number(eth[1]) + 1
  const found = /\bport:?\s*(\d+)/i.exec(p.name) ?? /(\d+)\s*$/.exec(p.name) ?? /\bport:?\s*(\d+)/i.exec(p.long_name)
  return found ? Number(found[1]) : (p.number ?? p.id)
}

const slotOf = (p: Port) => Number(SLOT_NAME.exec(p.name)?.[2] ?? 0)

/** Which switch of a stack a port is on; 0 when its name does not say. */
const unitOf = (p: Port) => Number((/(\d+)\/\d+\/\d+/.exec(p.name) ?? /\bUnit:?\s*(\d+)/i.exec(p.long_name))?.[1] ?? 0)

/** Two ports can share one cage (Gi1/1/1 and Te1/1/1): the one in use, else the faster. */
function drawnBefore(a: Port, b: Port): boolean {
  const up = (p: Port) => p.oper_status === 'up'
  if (up(a) !== up(b)) return up(a)
  return (a.speed_bps ?? 0) > (b.speed_bps ?? 0)
}

/** The switch's own ports, and those of modules by slot and number. */
function split(ports: Port[], numberOf: (p: Port) => number) {
  const slotted = ports.filter((p) => SLOT_NAME.test(p.name))
  // Without a slot in its name it is a management port, not on the front.
  const on = slotted.length ? slotted : ports
  const first = Math.min(...on.map(slotOf))
  const modules = new Map<number, Map<number, Port>>()
  for (const p of on) {
    const slot = slotOf(p)
    if (slot === first) continue
    const of = modules.get(slot) ?? new Map<number, Port>()
    modules.set(slot, of)
    const there = of.get(numberOf(p))
    if (!there || drawnBefore(p, there)) of.set(numberOf(p), p)
  }
  return { main: on.filter((p) => slotOf(p) === first), modules }
}

function block(places: Place[], rows: number, sfp: boolean, across = false): Block {
  if (rows === 1) return { sfp, rows, top: places, bottom: [] }
  const half = Math.ceil(places.length / 2)
  const above = (i: number) => (across ? i < half : i % 2 === 0)
  return { sfp, rows, top: places.filter((_, i) => above(i)), bottom: places.filter((_, i) => !above(i)) }
}

export interface Fit {
  /** Ports of the device that are in no group. */
  missing: number[]
  /** Numbers in a group that the device does not have, or in two groups. */
  extra: number[]
}

/** Whether groups hold every port exactly once. */
export function fitOf(groups: PortGroup[], numbers: number[]): Fit {
  const count = (list: number[]) => {
    const n = new Map<number, number>()
    for (const v of list) n.set(v, (n.get(v) ?? 0) + 1)
    return n
  }
  const placed = count(groups.flatMap(numbersOf))
  const have = count(numbers)
  const more = (a: Map<number, number>, b: Map<number, number>) => [...a].filter(([n, c]) => c > (b.get(n) ?? 0)).map(([n]) => n).sort((x, y) => x - y)
  return { missing: more(have, placed), extra: more(placed, have) }
}

export const fits = (f: Fit) => f.missing.length === 0 && f.extra.length === 0

/** Nothing while somebody still types. */
export function numbersOf(g: PortGroup): number[] {
  if (!(g.first >= 1 && g.last >= g.first && g.last <= 9999)) return []
  return Array.from({ length: g.last - g.first + 1 }, (_, i) => g.first + i)
}

/** Models whose ports do not say where they are. */
const MODELS: Array<{ model: RegExp; groups: PortGroup[] }> = [
  // It calls all of its ports "10G - Level".
  {
    model: /ES-?16-?XG|EdgeSwitch ?16 ?XG/i,
    groups: [
      { first: 1, last: 12, kind: 'sfp', rows: 2 },
      { first: 13, last: 16, kind: 'rj45', rows: 1 },
    ],
  },
  {
    model: /^UDM-?SE$/i,
    groups: [
      { first: 1, last: 8, kind: 'rj45', rows: 2 },
      { first: 9, last: 9, kind: 'rj45', rows: 1 },
      { first: 10, last: 11, kind: 'sfp', rows: 2 },
    ],
  },
]

interface Drawn {
  key: string
  ports: number
  model: RegExp
  /** What its description starts with: every 24-port EdgeSwitch has one model. */
  product?: string
  /** Slots it has room for, with the ports of the one module it knows. */
  modules?: Record<number, number>
}

const DRAWN: Drawn[] = [
  { key: 'udm-se', ports: 11, model: /^UDM-?SE$/i },
  { key: 'usw-pro-48-poe', ports: 52, model: /^(UBNT-US48PRO-POE|USW-PRO-48-POE)$/i },
  { key: 'es-16-xg', ports: 16, model: /ES-?16-?XG|EdgeSwitch ?16 ?XG/i },
  { key: 'es-8-150w', ports: 10, model: /^ES-8-150W$/i, product: 'EDGESWITCH 8 150W' },
  { key: 'es-24-250w', ports: 26, model: /^ES-24-250W$/i, product: 'EDGESWITCH 24 250W' },
  { key: 'es-24-500w', ports: 26, model: /^ES-24-500W$/i, product: 'EDGESWITCH 24 500W' },
  { key: 'es-48-500w', ports: 52, model: /^ES-48-500W$/i, product: 'EDGESWITCH 48 500W' },
  { key: 'es-48-750w', ports: 52, model: /^ES-48-750W$/i, product: 'EDGESWITCH 48 750W' },
  { key: 'c4500x-16', ports: 16, model: /^WS-C4500X-16/i, modules: { 2: 8 } },
]

const upTo = (numbers: number[], last: number) => numbers.length === last && [...numbers].sort((a, b) => a - b).every((n, i) => n === i + 1)

/** A drawing never hides a port and never shows one that is not there. */
function drawingOf(d: PanelDevice, main: number[], modules: Unit['modules']): string | undefined {
  const model = modelKey(d.model ?? '')
  const product = modelKey(d.description?.split(',')[0] ?? '')
  const found = DRAWN.find((x) => x.model.test(model) || x.product === product)
  if (!found || !upTo(main, found.ports)) return undefined
  const known = [...modules].every(([slot, ports]) => upTo([...ports.keys()], found.modules?.[slot] ?? -1))
  return known ? found.key : undefined
}

/** The groups Sentinel's own rules make: copper in twelves, then modules. */
function autoGroups(places: Place[], d: PanelDevice): Block[] {
  const isSfp = ({ port: p }: Place) => SFP_WORD.test(`${p.name} ${p.long_name}`) || SFP_MODEL.test(d.model ?? '') || FAST_CISCO.test(p.name) || FAST_CISCO.test(p.long_name)
  const copper = places.filter((p) => !isSfp(p))
  const sfp = places.filter(isSfp)
  const rows = copper.length > 8 || (copper.length === 0 && sfp.length > 12) ? 2 : 1
  const cut = (list: Place[], size: number, of: boolean) => {
    const blocks: Block[] = []
    for (let i = 0; i < list.length; i += size) blocks.push(block(list.slice(i, i + size), rows, of))
    return blocks
  }
  return [...cut(copper, 12, false), ...cut(sfp, 12 * rows, true)]
}

function unitPanel(unit: number, label: string, ports: Port[], d: PanelDevice): Unit {
  const fromZero = countsFromZero(d)
  const numberOf = (p: Port) => portNumber(p, fromZero)
  const { main, modules } = split(ports, numberOf)
  const numbers = main.map(numberOf)
  const numbered = new Set(numbers).size === numbers.length
  const places = main
    .map((port): Place => ({ port, number: numberOf(port), text: numbered ? String(numberOf(port)) : port.name }))
    .sort((a, b) => a.number - b.number || a.port.id - b.port.id)
  const known = [d.saved, MODELS.find((m) => m.model.test(modelKey(d.model ?? '')))?.groups].find((g) => g && fits(fitOf(g, numbers)))
  const byNumber = new Map(places.map((p) => [p.number, p]))
  const blocks = known ? known.map((g) => block(numbersOf(g).flatMap((n) => byNumber.get(n) ?? []), g.rows, g.kind === 'sfp', g.across)) : autoGroups(places, d)
  const rows = Math.max(1, ...blocks.map((b) => b.rows))
  for (const [slot, of] of [...modules].sort(([a], [b]) => a - b)) {
    const list = [...of].sort(([a], [b]) => a - b).map(([number, port]): Place => ({ port, number, text: String(number) }))
    blocks.push({ ...block(list, rows, true), label: `Module ${slot}` })
  }
  return { unit, label, blocks, numbered, main: new Map(places.map((p) => [p.number, p.port])), modules, drawing: drawingOf(d, numbers, modules) }
}

/** The front of a device: one switch, or each of a stack. */
export function panelOf(ports: Port[], d: PanelDevice): Unit[] {
  const real = ports.filter((p) => p.kind === 'physical' && !p.gone)
  const units = [...new Set(real.map(unitOf).filter((u) => u > 0))].sort((a, b) => a - b)
  if (units.length > 1) return units.map((u) => unitPanel(u, `Switch ${u}`, real.filter((p) => unitOf(p) === u), d))
  return real.length ? [unitPanel(0, '', real, d)] : []
}

/** What is drawn now as groups to change: the switch's own ports only. */
export function groupsOf(unit: Unit): PortGroup[] {
  return unit.blocks
    .filter((b) => !b.label)
    .flatMap((b) => {
      const [first, second] = b.top
      const across = b.rows === 2 && !!first && second?.number === first.number + 1
      const inOrder = across ? [...b.top, ...b.bottom] : b.top.flatMap((p, i) => [p, ...(b.bottom[i] ? [b.bottom[i]] : [])])
      const groups: PortGroup[] = []
      for (const { number } of inOrder) {
        const last = groups.at(-1)
        if (last && number === last.last + 1) last.last = number
        else groups.push({ first: number, last: number, kind: b.sfp ? 'sfp' : 'rj45', rows: b.rows, across })
      }
      return groups
    })
}
