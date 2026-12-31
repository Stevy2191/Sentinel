import { portState, type Port } from '../devices/ports'
import { bits } from '../status/graph'
import type { ChangeKind, Drawing, Grid, Ground, MapChange, MapLink, NetworkMap, Point, Rect } from './map'

/** What the server takes (`POST /maps/{id}/changes`). */
export type Change =
  | { kind: 'move'; host_id: number; row: number; column: number }
  | { kind: 'name'; host_id?: number; site_id?: number; name: string }
  | { kind: 'center'; site_id: number }
  | { kind: 'hide'; host_id?: number; link_id?: number }
  | { kind: 'note'; ground: Ground; row: number; column: number; text: string }
  | { kind: 'zone'; ground: Ground; row: number; column: number; rows: number; units: number; name: string }
  | { kind: 'link'; from: number; to: number; label: string; cable: boolean; from_port?: number; to_port?: number; service_id?: number }

/** What is changed and not saved yet. */
export interface Pending {
  add: Change[]
  /** Ids of saved ones that are taken back. */
  remove: number[]
}

export const NOTHING: Pending = { add: [], remove: [] }
export const isDirty = (p: Pending) => p.add.length + p.remove.length > 0

/** The ids of changes that are not saved count up from here. */
const UNSAVED = 2 ** 39
export const isUnsaved = (id: number) => id >= UNSAVED

export const MOST = { name: 60, note: 120 }

/** A box has one place and one name, and a map one middle; a second note is another note. */
const about = (c: Change): string | null =>
  c.kind === 'move' ? `move ${c.host_id}` : c.kind === 'name' ? `name ${c.host_id ?? ''} ${c.site_id ?? ''}` : c.kind === 'center' ? 'center' : c.kind === 'hide' ? `hide ${c.host_id ?? ''} ${c.link_id ?? ''}` : null

/** With more; the later one counts. */
export function withMore(p: Pending, ...more: Change[]): Pending {
  const add = [...p.add]
  for (const c of more) {
    const at = about(c) === null ? -1 : add.findIndex((o) => about(o) === about(c))
    if (at >= 0) add.splice(at, 1)
    add.push(c)
  }
  return { ...p, add }
}

/** Draws a link that was only worked out as the cable it is. */
export const confirmed = ({ a, b }: MapLink): Change[] =>
  a.host_id === null || b.host_id === null ? [] : [{ kind: 'link', from: a.host_id, to: b.host_id, label: '', cable: true, ...(a.port_id !== null && { from_port: a.port_id }), ...(b.port_id !== null && { to_port: b.port_id }) }]

/** The ports a cable can be in, those that are up first, as only these can
 * have one that works. */
export function portChoices(ports: Port[]): Array<{ value: string; label: string }> {
  const up = (p: Port) => portState(p) === 'up'
  const can = ports.filter((p) => !p.gone && p.kind === 'physical')
  return [...can.filter(up), ...can.filter((p) => !up(p))].map((p) => {
    const state = up(p) ? ['up', p.speed_bps && bits(p.speed_bps)].filter(Boolean).join(', ') : 'down'
    return { value: String(p.id), label: [p.name, p.description, state].filter(Boolean).join(' · ') }
  })
}

/** Without this one. */
export function without(p: Pending, id: number): Pending {
  if (isUnsaved(id)) return { ...p, add: p.add.filter((_, i) => i !== id - UNSAVED) }
  return p.remove.includes(id) ? p : { ...p, remove: [...p.remove, id] }
}

type Subject = Pick<MapChange, 'kind'> & { host_id?: number; site_id?: number }

/** As if nobody had ever moved or named it: what is saved goes too. */
export function cleared(p: Pending, saved: MapChange[], s: Subject): Pending {
  const add = p.add.filter((c) => !(c.kind === s.kind && 'host_id' in c === (s.host_id !== undefined) && (s.host_id !== undefined ? 'host_id' in c && c.host_id === s.host_id : 'site_id' in c && c.site_id === s.site_id)))
  const own = saved.filter((c) => c.kind === s.kind && (s.host_id !== undefined ? c.host_id === s.host_id : c.site_id === s.site_id && c.site_id !== null))
  return { add, remove: [...new Set([...p.remove, ...own.map((c) => c.id)])] }
}

/** A box is this high. */
const BOX = 44

const inside = (r: Rect, p: Point) => p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h
export const sameGround = (a: Ground, b: Ground) => (a === 'shared' || b === 'shared' ? a === b : a.site === b.site)

/** The grid at a point: that of the frame there, else the one that all sites
 * share. */
export function gridAt(d: Drawing, p: Point): Grid | undefined {
  const frame = d.frames.find((f) => inside(f.rect, p))
  return d.grids.find((g) => (frame ? g.ground !== 'shared' && g.ground.site === frame.site : g.ground === 'shared'))
}

export interface Slot {
  row: number
  column: number
}

/** The slot whose upper left corner is nearest. Below the last row is a new
 * one. */
export function slotAt(d: Drawing, g: Grid, p: Point): Slot {
  const column = Math.max(0, Math.round((p.x - g.x) / d.half[0]))
  const last = g.rows[g.rows.length - 1]
  if (!last) return { row: 0, column }
  if (p.y > last.y + BOX) return { row: last.row + 1, column }
  const near = g.rows.reduce((a, b) => (Math.abs(b.y - p.y) < Math.abs(a.y - p.y) ? b : a))
  return { row: near.row, column }
}

/** Moves a box to a slot. One that stands there changes places with it. */
export function moves(d: Drawing, g: Grid, device: number, to: Slot): Change[] {
  const slot = (n: { rect: Rect }) => slotAt(d, g, n.rect)
  const own = d.nodes.find((n) => n.devices.includes(device))
  if (!own) return []
  const from = slot(own)
  const alone = own.devices.length === 1
  if (alone && from.row === to.row && from.column === to.column) return []
  const far = (n: { rect: Rect }) => Math.abs(slot(n).column - to.column)
  const there = d.nodes
    .filter((n) => n !== own && n.devices.length === 1 && gridAt(d, { x: n.rect.x + n.rect.w / 2, y: n.rect.y }) === g && slot(n).row === to.row)
    .filter((n) => slot(n).column < to.column + unitsOf(d, own.rect.w) && to.column < slot(n).column + unitsOf(d, n.rect.w))
    .sort((a, b) => far(a) - far(b))[0]
  const other = there?.devices[0]
  if (!alone || !there || other === undefined) return [{ kind: 'move', host_id: device, ...to }]
  return [
    { kind: 'move', host_id: device, ...slot(there) },
    { kind: 'move', host_id: other, ...from },
  ]
}

/** Where that is on the map. */
export function rectOf(d: Drawing, g: Grid, s: Slot, units: number, rows = 1): Rect {
  const y = (row: number) => {
    const last = g.rows[g.rows.length - 1]
    return g.rows.find((r) => r.row === row)?.y ?? (last ? last.y + (row - last.row) * (BOX + 40) : 0)
  }
  const top = y(s.row)
  return { x: g.x + s.column * d.half[0], y: top, w: units * d.half[0] - d.half[1], h: y(s.row + rows - 1) + BOX - top }
}

export const unitsOf = (d: Drawing, w: number) => Math.max(1, Math.round((w + d.half[1]) / d.half[0]))

/** The slots between two corners, inside one grid. */
export function area(d: Drawing, g: Grid, a: Point, b: Point): Slot & { rows: number; units: number } {
  const [x1, x2] = a.x < b.x ? [a.x, b.x] : [b.x, a.x]
  const [y1, y2] = a.y < b.y ? [a.y, b.y] : [b.y, a.y]
  const most = Math.max(g.units, 2)
  const column = Math.min(most - 2, Math.max(0, Math.floor((x1 - g.x) / d.half[0])))
  const units = Math.max(2, Math.min(most, Math.ceil((x2 - g.x) / d.half[0])) - column)
  // Every row that it touches.
  const rows = g.rows.filter((r) => r.y + BOX >= y1 && r.y <= y2).map((r) => r.row)
  const row = rows[0] ?? slotAt(d, g, { x: x1, y: y1 }).row
  return { row, column, rows: Math.max(1, (rows[rows.length - 1] ?? row) - row + 1), units }
}

const VERBS: Record<ChangeKind, string> = { move: 'Moved', name: 'Named', center: 'Put', hide: 'Hid', note: 'Note', zone: 'Zone', link: 'Drew' }

/** "Drew core-sw-01 to dr-san-01". */
export function describe(c: MapChange): string {
  const host = c.host ?? 'another site'
  const ends = `${host} to ${c.other ?? 'another site'}`
  switch (c.kind) {
    case 'name':
      return `${VERBS.name} ${c.site ?? host} “${c.words}”`
    case 'center':
      return `${VERBS.center} ${c.site ?? 'a site'} in the center`
    case 'hide':
      return c.link_id === null ? `${VERBS.hide} ${host}` : `${VERBS.hide} the link ${ends}`
    case 'link':
      return `${VERBS.link} ${c.words ? `“${c.words}”, ` : ''}${ends}`
    case 'note':
    case 'zone':
      return `${VERBS[c.kind]} “${c.words}”`
    default:
      return `${VERBS.move} ${host}`
  }
}

/** A saved or new change as it is asked for, to change a part of it. */
export function again(c: MapChange, words: string): Change | null {
  if (!c.spot?.ground) return null
  const { ground, row, column, rows, units } = c.spot
  return c.kind === 'note' ? { kind: 'note', ground, row, column, text: words } : { kind: 'zone', ground, row, column, rows, units, name: words }
}

export const movedHosts = (m: NetworkMap) => new Set(m.changes.flatMap((c) => (c.kind === 'move' && c.host_id !== null ? [c.host_id] : [])))
