import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { byPath } from '../inventory/queries'
import { LIVE } from '../live/live'
import { bits } from '../status/graph'
import { HOST_STATES, type HostState, type StateLook, type Tone } from '../status/states'
import { relative } from '../time/format'
import type { Tiles } from './geo'

/** `GET /maps`. */
export interface MapChoice {
  id: number
  name: string
  is_site: boolean
  /** The folders above it, the highest first. */
  above: string[]
  sites: number
  devices: number
  /** How many of them are down or cut off. */
  down: number
}

export interface Point {
  x: number
  y: number
}

export interface Rect extends Point {
  w: number
  h: number
}

export type Tier = 'internet' | 'edge' | 'core' | 'distribution' | 'access'
export const TIERS: Tier[] = ['internet', 'edge', 'core', 'distribution', 'access']

export interface Node {
  /** More than one is "+ N more". */
  devices: number[]
  tier: Tier
  rect: Rect
}

/** Every cable between two boxes. */
export interface Line {
  links: number[]
  from: number
  to: number
  standby: boolean
  pair: boolean
  path: Point[]
  /** Lines with the same number share the first part of the way. */
  trunk: number | null
  label: Rect | null
}

/** What something stands in: the frame of a site, or what all sites share. */
export type Ground = 'shared' | { site: number | null }

/** The slots of a ground, for what is put there by hand. */
export interface Grid {
  ground: Ground
  /** The left edge of the first half column. */
  x: number
  /** Half columns. */
  units: number
  rows: Array<{ row: number; y: number }>
}

/** Where everything is. The server decides; nothing is moved here. */
export interface Drawing {
  width: number
  height: number
  /** The site that the others stand around. */
  center?: number | null
  frames: Array<{ site: number | null; rect: Rect; title: Rect }>
  nodes: Node[]
  lines: Line[]
  captions: Array<{ caption: { tier: Tier } | 'not_linked'; rect: Rect }>
  notes: Array<{ id: number; rect: Rect }>
  zones: Array<{ id: number; rect: Rect; title: Rect }>
  grids: Grid[]
  /** The width of a half column, and how much of it stays free beside a box. */
  half: [number, number]
  /** Only boxes in a grid: no map without a fault was found. */
  plain: boolean
}

export interface MapDevice {
  id: number
  name: string
  /** Its name on this map, when that is another one. */
  label: string | null
  kind: 'firewall' | 'router' | 'switch' | 'access_point' | 'server' | 'hypervisor'
  site_id: number | null
  /** The VLAN of its address, when the map is grouped by VLAN. */
  vlan: number | null
  address: string | null
  state: HostState
  since: number | null
  /** The worst of it and its checks. */
  health: 'critical' | 'warning' | 'unknown' | 'pending' | 'ok' | 'downtime' | null
  stations: number
  /** On it, but not on the map. */
  access_points: number
  servers: number
  hypervisors: number
  /** The site it runs at, when that is another than its own. */
  runs_at: string | null
}

export interface MapEnd {
  /** Null: the internet, or something outside this map. */
  host_id: number | null
  /** The site it is in, when it is a device outside this map. */
  site_id?: number | null
  port_id: number | null
  port: string | null
  description: string | null
  /** Null when the device does not say. */
  up: boolean | null
}

export interface MapLink {
  id: number
  a: MapEnd
  b: MapEnd
  basis: 'both_ends' | 'one_end' | 'person' | 'worked_out' | 'port' | 'reached'
  sources: string[]
  state: 'up' | 'down' | 'unknown'
  /** Nobody has seen it for a day. */
  faded: boolean
  speed_bps: number | null
  forward_bps: number | null
  back_bps: number | null
  /** Percent, the busier direction. */
  used: number | null
  /** Per second. */
  errors: number | null
  read_at: number | null
  last_seen: number | null
  /** The change that drew it. */
  change_id: number | null
  label: string | null
  /** Drawn by hand, and no cable. */
  line: boolean
  /** Gives it its color. */
  service: { id: number; name: string; host_id: number; state: 'ok' | 'warning' | 'critical' | 'unknown' | 'pending' | 'off' } | null
  /** Its part in a redundancy group: between the two of a pair, a backup that
   * waits, or one that carries the traffic now. */
  redundancy: 'pair' | 'standby' | 'in_use' | null
}

export type ChangeKind = 'move' | 'name' | 'center' | 'hide' | 'note' | 'zone' | 'link'

/** Something that was changed by hand. */
export interface MapChange {
  id: number
  kind: ChangeKind
  host_id: number | null
  host: string | null
  other_id: number | null
  other: string | null
  site_id: number | null
  site: string | null
  link_id: number | null
  /** It is a cable, and other maps show it too. */
  cable: boolean
  /** The name, the note, or what a link is. */
  words: string
  spot: { ground: Ground | null; row: number; column: number; rows: number; units: number } | null
  service_id: number | null
  by: string
  at: number
}

export interface NetworkMap {
  id: number
  name: string
  version: number
  drawing: Drawing
  sites: Array<{ id: number; name: string; label: string | null }>
  /** Sites outside this map that something on it is linked to. */
  neighbors?: Array<{ id: number; name: string }>
  devices: MapDevice[]
  links: MapLink[]
  tidied: { at: number; by: string } | null
  changes: MapChange[]
  /** Goes up when somebody saves changes by hand. */
  revision: number
  /** Who did last. */
  changed: { at: number; by: string } | null
  group: Group
  /** Only the devices that route are on it. */
  routing: boolean
  can_edit: boolean
  now: number
}

/** What stands together in a frame; nothing does by role. */
export type Group = 'site' | 'role' | 'vlan'

/** What each person sees of a map, kept in their browser. */
export interface MapView {
  access: boolean
  access_points: boolean
  servers: boolean
  fold: number
  group: Group
  /** Only the devices that route. */
  routing: boolean
  /** What gives lines their color. */
  color: 'use' | 'errors'
  /** The address instead of what is on the device. */
  addresses: boolean
  /** Dots move on the lines, as much as there is traffic. */
  traffic: boolean
}

export const DEFAULT_VIEW: MapView = { access: true, access_points: false, servers: false, fold: 6, group: 'site', routing: false, color: 'use', addresses: false, traffic: false }

/** The part that the server needs. */
export const viewRequest = ({ access, access_points, servers, fold, group, routing }: MapView) => ({ access, access_points, servers, fold, group, routing })
export const viewQuery = (v: MapView) => new URLSearchParams(Object.entries(viewRequest(v)).map(([k, x]) => [k, String(x)])).toString()

/** Traffic is read once a minute, and nothing announces it. */
const EVERY = 60_000
/** On a map that somebody watches, more often. */
const OFTEN = 10_000

export const useMapChoices = () =>
  useQuery({ queryKey: ['maps'], queryFn: async ({ signal }) => (await api<MapChoice[]>('GET', '/maps', undefined, signal)).sort((a, b) => byPath({ path: [...a.above, a.name] }, { path: [...b.above, b.name] })), refetchInterval: EVERY, meta: LIVE })

/** `GET /maps/places`. */
export interface Places {
  /** Null: no background. */
  tiles: Tiles | null
  /** The cables between two sites. */
  links: SiteLink[]
  now: number
}

/** A circuit that leads to another site. */
export interface SiteCircuit {
  id: number
  name: string
  provider: string
  /** The site that it is written down for. */
  site_id: number
  used_for: 'primary' | 'backup'
  state: 'up' | 'down' | 'off' | 'unknown'
  speed_bps: number | null
  used: number | null
  /** Toward the site, and away from it. */
  in_bps: number | null
  out_bps: number | null
  host_id: number | null
  host: string | null
  port: string | null
  /** The cable that it is, when that is known too. */
  link_id: number | null
}

/** Everything between two sites. */
export interface SiteLink {
  a: number
  b: number
  links: MapLink[]
  circuits: SiteCircuit[]
}

export const usePlaces = () =>
  useQuery({ queryKey: ['maps', 'places'], queryFn: ({ signal }) => api<Places>('GET', '/maps/places', undefined, signal), refetchInterval: EVERY, meta: LIVE })

export const mapKey = (folder: number, view: MapView) => ['maps', folder, viewQuery(view)]

/** `watching`: the whole page is this map, so its numbers come faster. A
 * hidden tab asks for nothing, and the server stops by itself then. */
export const useNetworkMap = (folder: number | undefined, view: MapView, watching = false) =>
  useQuery({
    enabled: folder !== undefined,
    queryKey: mapKey(folder ?? 0, view),
    queryFn: ({ signal }) => api<NetworkMap>('GET', `/maps/${folder}?${viewQuery(view)}${watching ? '&watching=true' : ''}`, undefined, signal),
    refetchInterval: watching ? OFTEN : EVERY,
    placeholderData: keepPreviousData,
    meta: LIVE,
  })

/** The folder of the map that shows a host, or null. */
export const useMapOf = (host: number, enabled: boolean) =>
  useQuery({ enabled, queryKey: ['host', host, 'map'], queryFn: ({ signal }) => api<{ folder: number | null }>('GET', `/hosts/${host}/map`, undefined, signal), select: (d) => d.folder, meta: LIVE })

/** The map to open: what the address says, what was open last, or the one
 * with the most on it. */
export function openWhich(choices: MapChoice[], wanted: number | null, last: number | null): MapChoice | undefined {
  const by = (id: number | null) => choices.find((c) => c.id === id)
  return by(wanted) ?? by(last) ?? [...choices].sort((a, b) => b.devices - a.devices || b.above.length - a.above.length)[0]
}

/** The smallest map with several sites that this one is part of. */
export function wholeOf(choices: MapChoice[], which: MapChoice): MapChoice | undefined {
  if (which.sites > 1) return which
  const holds = (c: MapChoice) => c.sites > 1 && [...c.above, c.name].every((n, i) => which.above[i] === n)
  return choices.filter(holds).sort((a, b) => b.above.length - a.above.length)[0]
}

/** The internet, and everything outside this map. */
export const INTERNET = -1
export const ELSEWHERE = -2
/** From here down, one box for each other site: that with the id 5 is -1005. */
const OTHER_SITE = -1000
export const boxOfSite = (site: number) => OTHER_SITE - site
export const siteOfBox = (box: number) => (box < OTHER_SITE ? OTHER_SITE - box : null)

const DOWNTIME: StateLook = { icon: '☾', word: 'Downtime', name: 'In downtime', tone: 'muted' }

/** One that is up but has checks in trouble is not simply green. */
export function deviceLook(d: MapDevice): StateLook {
  if (d.health === 'downtime') return DOWNTIME
  const state = HOST_STATES[d.state]
  if (d.state !== 'up' && d.state !== 'none') return state
  if (d.health === 'critical') return { ...state, icon: '▲', name: `${state.name}, with a critical check`, tone: 'crit' }
  if (d.health === 'warning') return { ...state, icon: '▲', name: `${state.name}, with a warning`, tone: 'warn' }
  if (d.health === 'unknown') return { ...state, icon: '?', name: `${state.name}, with a check that says unknown`, tone: 'unkn' }
  return state
}

/** What is down, before what is only cut off by it. */
export const downOn = (map: NetworkMap) =>
  map.devices.filter((d) => isDown(d)).sort((a, b) => a.state.localeCompare(b.state) || nameOf(a).localeCompare(nameOf(b), 'en', { numeric: true }))

export const isDown = (d: MapDevice) => d.health !== 'downtime' && (d.state === 'down' || d.state === 'unreachable')

/** Its name on this map. */
export const nameOf = (d: { name: string; label: string | null }) => d.label ?? d.name

const WORST: Tone[] = ['crit', 'unkn', 'warn', 'muted', 'ok']
/** The one that needs a look the most. */
export const worstTone = (tones: Tone[]): Tone => WORST.find((t) => tones.includes(t)) ?? 'ok'

export const count = (n: number, one: string, more = `${one}s`) => `${n.toLocaleString('en-US')} ${n === 1 ? one : more}`

/** "38 dev. · 8 APs": what is on a device but not on the map. */
export function onIt(d: MapDevice): string {
  const parts = [d.servers > 0 && count(d.servers, 'server'), d.hypervisors > 0 && count(d.hypervisors, 'hypervisor'), d.access_points > 0 && count(d.access_points, 'AP')].filter(Boolean)
  // The servers, hypervisors and access points are among the stations.
  if (d.stations > 0 && d.servers + d.hypervisors === 0) parts.unshift(parts.length > 0 ? `${d.stations} dev.` : count(d.stations, 'device'))
  return parts.join(' · ')
}

export interface BoxLook {
  icon: string
  name: string
  /** The second line. */
  more: string
  tone: Tone
  /** All of it in words, on hover and for screen readers. */
  full: string
  /** It has a second line around it, as other machines run on it. */
  hypervisor?: boolean
}

/** How a box looks. A folded one never hides that something is down. */
export function boxLook(node: Node, devices: Map<number, MapDevice>, view: Pick<MapView, 'addresses'>, now: number, neighbors: NetworkMap['neighbors'] = []): BoxLook {
  const [first] = node.devices
  if (first === INTERNET) return { icon: '', name: 'Internet', more: '', tone: 'muted', full: 'Internet' }
  if (first === ELSEWHERE) return { icon: '', name: 'Other sites', more: '', tone: 'muted', full: 'Other sites, which are not on this map' }
  const other = first === undefined ? null : siteOfBox(first)
  if (other !== null) {
    const name = neighbors.find((s) => s.id === other)?.name ?? 'Another site'
    return { icon: '', name, more: '', tone: 'muted', full: `Site ${name}` }
  }
  const own = node.devices.flatMap((id) => devices.get(id) ?? [])
  if (node.devices.length > 1) {
    const tone = worstTone(own.map((d) => deviceLook(d).tone))
    const down = own.filter((d) => isDown(d)).length
    const trouble = own.filter((d) => ['crit', 'warn', 'unkn'].includes(deviceLook(d).tone)).length
    const more = down > 0 ? `${down} down` : trouble > 0 ? `${trouble} with a problem` : tone === 'ok' ? 'all OK' : ''
    const name = `+ ${node.devices.length} more`
    return { icon: '', name, more, tone, full: `${node.devices.length} more${more && `, ${more}`}: ${own.map((d) => d.name).join(', ')}` }
  }
  const d = own[0]
  if (!d) return { icon: '', name: '', more: '', tone: 'muted', full: '' }
  const look = deviceLook(d)
  const hypervisor = d.kind === 'hypervisor'
  const since = d.since === null ? '' : ` ${relative(new Date(d.since * 1000), new Date(now * 1000)).replace(/ ago$/, '')}`
  const more = d.state === 'down' ? `down${since}` : d.state === 'unreachable' ? 'unreachable' : view.addresses ? (d.address ?? '') : onIt(d) || (hypervisor ? 'hypervisor' : '')
  return { icon: look.icon, name: nameOf(d), more, tone: look.tone, hypervisor, full: [nameOf(d), d.label && d.name, hypervisor && 'hypervisor', look.name, d.address, onIt(d)].filter(Boolean).join(', ') }
}

const SAID: Record<string, string> = { lldp: 'LLDP', cdp: 'CDP', person: 'by hand', mac_table: 'MAC tables', arp: 'ARP tables', vpn: 'VPN tunnel', ospf: 'OSPF', bgp: 'BGP' }

/** Nobody has seen a link: `a` is reached through `b`, as its host page says. */
export const isReached = (l: MapLink) => l.basis === 'reached'

const REACHED: Record<string, string> = { person: 'By hand, on the page of the host', links: 'Links that were seen before', traceroute: 'Traceroute' }

/** How a link is known. */
export function saidBy(l: MapLink): string {
  if (l.basis === 'port') return "The port's role is internet"
  if (isReached(l)) return l.sources.map((s) => REACHED[s] ?? s).join(', ')
  const by = l.sources.map((s) => SAID[s] ?? s).join(', ')
  if (l.basis === 'person') return 'Drawn by hand'
  if (l.basis === 'worked_out') return 'Probably: from MAC tables only'
  return l.basis === 'both_ends' ? `Both ends (${by})` : `One end (${by})`
}

/** The ports that do not agree, when only one of them is up: mostly the wrong
 * port was chosen. */
export function odd({ a, b, state }: Pick<MapLink, 'a' | 'b' | 'state'>): string {
  if (state !== 'down' || a.up === null || b.up === null || a.up === b.up) return ''
  const [up, down] = a.up ? [a, b] : [b, a]
  return `${down.port} is down, ${up.port} is up`
}

/** Older than this, a reading says nothing about now. */
export const STALE = 15 * 60

export interface LineLook {
  /** `drawn`: by hand, and nothing gives it a color. */
  tone: Tone | 'drawn'
  /** `broken`: down. `guess`: worked out from MAC tables only. `drawn`: no
   * cable. `reached`: only known as Reached through. */
  dash: 'broken' | 'guess' | 'drawn' | 'reached' | null
  /** The words on the line, the longest first. */
  words: string[]
}

/** 10 Gb/s as "10G". */
export function shortSpeed(bps: number): string {
  const [n, unit] = bps >= 1e9 ? [bps / 1e9, 'G'] : [bps / 1e6, 'M']
  return `${Math.round(n * 10) / 10}${unit}`
}

export function speeds(links: MapLink[]): string {
  const all = links.flatMap((l) => l.speed_bps ?? [])
  const first = all[0]
  if (first === undefined || all.length < links.length || all.some((s) => s !== first)) return links.length > 1 ? `${links.length}×` : ''
  return `${links.length > 1 ? `${links.length}×` : ''}${shortSpeed(first)}`
}

export const percent = (n: number) => `${n > 0 && n < 1 ? '<1' : Math.round(n)}%`
const perSecond = (n: number) => `${n >= 10 ? Math.round(n) : n >= 0.1 ? n.toFixed(1) : '<0.1'}/s`

const FOLLOWS: Record<NonNullable<MapLink['service']>['state'], LineLook['tone']> = { ok: 'ok', warning: 'warn', critical: 'crit', unknown: 'unkn', pending: 'muted', off: 'muted' }

/** One that is no cable: it says what somebody wrote, in the color of a
 * service. */
function drawnLook(links: MapLink[]): LineLook {
  const words = links.flatMap((l) => l.label ?? []).join(', ')
  if (links.some((l) => l.state === 'down')) return { tone: 'crit', dash: 'broken', words: [words && `${words} · down`, 'down'].filter(Boolean) }
  const tones = links.map((l) => (l.service ? FOLLOWS[l.service.state] : 'drawn'))
  const tone = ORDER.filter((t) => tones.includes(t)).pop() ?? 'drawn'
  return { tone, dash: 'drawn', words: words ? [words] : [] }
}

/** How a line looks: what is down first, then what `color` asks for. */
export function lineLook(links: MapLink[], color: MapView['color'], now: number): LineLook {
  const cables = links.filter((l) => !l.line && !isReached(l))
  if (cables.length === 0 && links.length > 0) {
    const drawn = links.filter((l) => l.line)
    return drawn.length > 0 ? drawnLook(drawn) : { tone: 'muted', dash: 'reached', words: ['reached through'] }
  }
  const look = cableLook(cables, color, now)
  const label = links.flatMap((l) => l.label ?? []).join(', ')
  return label ? { ...look, words: [[label, look.words[0]].filter(Boolean).join(' · '), ...look.words] } : look
}

function cableLook(links: MapLink[], color: MapView['color'], now: number): LineLook {
  const down = links.filter((l) => l.state === 'down').length
  if (down > 0) {
    const all = down === links.length
    return { tone: 'crit', dash: all ? 'broken' : null, words: [all ? 'down' : `${down} of ${links.length} down`] }
  }
  const guess = links.length > 0 && links.every((l) => l.basis === 'worked_out')
  const dash = guess ? 'guess' : null
  const sign = guess ? '? ' : ''
  if (links.length > 0 && links.every((l) => l.faded)) return { tone: 'muted', dash, words: [`${sign}not seen lately`, `${sign}old`] }
  const read = links.filter((l) => l.read_at !== null && now - l.read_at < STALE)
  const values = read.flatMap((l) => (color === 'use' ? l.used : l.errors) ?? [])
  const speed = speeds(links)
  if (values.length === 0) {
    // Without a speed there is no share, but still how much goes through.
    const flow = color === 'use' && !speed ? read.flatMap((l) => [l.forward_bps, l.back_bps]).filter((v) => v !== null) : []
    return { tone: 'muted', dash, words: [`${sign}${flow.length ? bits(Math.max(...flow)) : speed}`.trim()].filter(Boolean) }
  }
  const most = Math.max(...values)
  if (color === 'errors') {
    const tone = most === 0 ? 'ok' : most < 1 ? 'warn' : 'crit'
    return { tone, dash, words: [`${sign}${most === 0 ? 'no errors' : perSecond(most)}`, `${sign}0`].slice(0, most === 0 ? 2 : 1) }
  }
  const tone = most < 70 ? 'ok' : most <= 90 ? 'warn' : 'crit'
  return { tone, dash, words: [`${sign}${percent(most)}${speed && ` · ${speed}`}`, `${sign}${percent(most)}`] }
}

/** How wide a letter is, as a part of its height: rather too much than too
 * little, because fonts differ. */
function wide(letter: string): number {
  if (/\p{M}|\p{Cf}/u.test(letter)) return 0
  // Chinese, Japanese, Korean and emoji are as wide as they are high.
  if (/[\p{sc=Han}\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Hangul}\p{Extended_Pictographic}\u3000-\u303f\u30fc\uff01-\uff60]/u.test(letter)) return 1.05
  if (/[\u2190-\u2193]/.test(letter)) return 1
  if (/[WM@%mw\u0428\u0429\u042e\u0448\u0449\u044e]/.test(letter)) return /[mw]/.test(letter) ? 0.8 : 0.98
  return /[\p{Lu}&]/u.test(letter) ? 0.68 : 0.55
}

/** About how wide words are, in the drawing's units. */
export const width = (words: string, size: number) => [...words].reduce((sum, letter) => sum + wide(letter), 0) * size

/** The first that fits, or nothing. */
export const fitting = (words: string[], room: number, size: number) => words.find((w) => width(w, size) <= room)

/** As large as it fits, but not smaller than can be read. */
export const shrunk = (words: string, room: number, size: number) => Math.max(size * 0.75, Math.min(size, room / width(words, 1)))

/** Shortened to the room there is. */
export function cut(words: string, room: number, size: number): string {
  if (width(words, size) <= room) return words
  const letters = [...words]
  while (letters.length > 0 && width(`${letters.join('')}…`, size) > room) letters.pop()
  return `${letters.join('')}…`
}

/** Two lines, broken between words. */
export function twoLines(words: string, room: number, size: number): string[] {
  const fits = (s: string) => width(s, size) <= room
  if (fits(words)) return [words]
  const all = words.split(' ')
  let first = ''
  while (all[0] !== undefined && fits(`${first} ${all[0]}`.trim())) first = `${first} ${all.shift()}`.trim()
  if (!first) return [cut(words, room, size)]
  return [first, cut(all.join(' '), room, size)]
}

/** The same for the name of a device. What tells it from others is often at
 * its end, so the middle goes. */
export function cutName(name: string, room: number, size: number): string {
  if (width(name, size) <= room) return name
  const start = [...name]
  const end = start.splice(Math.ceil(start.length / 2))
  const words = () => `${start.join('')}…${end.join('')}`
  while (start.length > 1 && width(words(), size) > room) {
    if (end.length >= start.length) end.shift()
    else start.pop()
  }
  return words()
}

/** Thin and dashed: it carries no traffic of people now. */
export const waits = (line: Line, links: Array<MapLink | undefined>) => line.pair || (line.standby && !links.some((l) => l?.redundancy === 'in_use'))

const ORDER: Array<LineLook['tone']> = ['muted', 'drawn', 'ok', 'warn', 'unkn', 'crit']

/** Worked out, or not seen at all. */
export const unsure = (look: LineLook | undefined) => look?.dash === 'guess' || look?.dash === 'reached'

/** The order to draw lines in. Those of a trunk come together, the worst
 * last, so that the part they share has its color. Those that nobody is sure
 * of come first: their dots would hide the others. */
export function inOrder(lines: Line[], looks: LineLook[]): number[][] {
  const rank = (i: number) => (unsure(looks[i]) ? -ORDER.length : 0) + ORDER.indexOf(looks[i]?.tone ?? 'muted')
  const groups = new Map<string, number[]>()
  lines.forEach((l, i) => {
    const key = l.trunk === null ? `line ${i}` : `trunk ${l.trunk}`
    groups.set(key, [...(groups.get(key) ?? []), i])
  })
  return [...groups.values()].map((g) => g.sort((a, b) => rank(a) - rank(b))).sort((a, b) => rank(a[a.length - 1] ?? 0) - rank(b[b.length - 1] ?? 0))
}

/** What someone chose: a box or a line, by what is in it, so that it stays
 * chosen when the map is drawn again. */
export type Chosen = { device: number } | { link: number } | { note: number } | { zone: number } | { site: number } | null

export const nodeOf = (d: Drawing, device: number) => d.nodes.find((n) => n.devices.includes(device))
export const lineOf = (d: Drawing, link: number) => d.lines.find((l) => l.links.includes(link))

/** The site outside this map that an end is in. */
export const neighborOf = (map: Pick<NetworkMap, 'neighbors'>, end: MapEnd | undefined) => map.neighbors?.find((s) => s.id === end?.site_id)?.name

/** The boxes that a link is between. */
export function endsOf(l: MapLink): [number, number] {
  const other = l.basis === 'port' ? INTERNET : ELSEWHERE
  const box = (e: MapEnd) => e.host_id ?? (e.site_id ? boxOfSite(e.site_id) : other)
  return [box(l.a), box(l.b)]
}

/** The links of a device that lead up or to one in the same row, and what
 * hangs from it on this map. */
export function around(map: NetworkMap, device: number) {
  const tier = new Map(map.drawing.nodes.flatMap((n) => n.devices.map((d) => [d, TIERS.indexOf(n.tier)] as const)))
  const ends = endsOf
  const rank = (id: number) => tier.get(id) ?? TIERS.length
  const others = map.links.flatMap((l) => {
    const [a, b] = ends(l)
    return a === device ? [{ l, rank: rank(b) }] : b === device ? [{ l, rank: rank(a) }] : []
  })
  const below = new Set<number>()
  const next = [device]
  for (let at = next.pop(); at !== undefined; at = next.pop()) {
    for (const l of map.links) {
      const [a, b] = ends(l)
      const other = a === at ? b : b === at ? a : undefined
      if (other === undefined || rank(other) <= rank(at) || below.has(other)) continue
      below.add(other)
      next.push(other)
    }
  }
  const own = map.devices.filter((d) => below.has(d.id))
  const sum = (f: (d: MapDevice) => number) => map.devices.filter((d) => d.id === device || below.has(d.id)).reduce((n, d) => n + f(d), 0)
  const kind = (k: MapDevice['kind']) => own.filter((d) => d.kind === k).length
  return {
    up: others.filter((o) => o.rank < rank(device)).map((o) => o.l),
    beside: others.filter((o) => o.rank === rank(device)).map((o) => o.l),
    switches: own.filter((d) => !['access_point', 'server', 'hypervisor'].includes(d.kind)).length,
    access_points: sum((d) => d.access_points) + kind('access_point'),
    servers: sum((d) => d.servers) + kind('server'),
    hypervisors: sum((d) => d.hypervisors) + kind('hypervisor'),
    stations: sum((d) => d.stations),
  }
}

/** Devices by name or address. */
export function find(map: NetworkMap, words: string): MapDevice[] {
  const w = words.trim().toLowerCase()
  if (!w) return []
  return map.devices.filter((d) => d.name.toLowerCase().includes(w) || d.label?.toLowerCase().includes(w) || (d.address ?? '').startsWith(w)).sort((a, b) => a.name.localeCompare(b.name, 'en', { numeric: true }))
}
