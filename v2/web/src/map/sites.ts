import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { HOST_STATES, type HostState, type Tone } from '../status/states'
import { relative } from '../time/format'
import { STALE, count, lineLook, nameOf, percent, speeds, type LineLook, type MapLink, type MapView, type Point, type Rect, type SiteCircuit, type SiteLink } from './map'

/** What a map of several sites shows. */
export type Shows = 'sites' | 'devices' | 'links'
export const SHOWS: Shows[] = ['sites', 'devices', 'links']
/** From so many sites on, it opens with one box per site. */
const MANY = 5

/** What the address says, what was chosen last, or what suits its size. */
export function showsOf(sites: number, wanted: string | null, kept: Shows | null): Shows {
  if (sites < 2) return 'devices'
  return SHOWS.find((s) => s === wanted) ?? kept ?? (sites >= MANY ? 'sites' : 'devices')
}

/** Where every site stands. The server decides. */
export interface SiteDrawing {
  width: number
  height: number
  main: number | null
  /** They stand in rows, with the words of links in the boxes. */
  rows: boolean
  /** Two lines of words in a box, not three. */
  small: boolean
  boxes: Array<{ site: number; rect: Rect; through: number | null }>
  internet: Rect | null
  internet_path: Point[]
  internet_label: Rect | null
  trunks: Point[][]
  lines: Array<{ a: number; b: number; path: Point[]; label: Rect | null }>
  /** Links that there was no room for. */
  more: number
  not_linked: Rect | null
  plain: boolean
}

export interface SiteOnMap {
  id: number
  name: string
  label: string | null
  head_id: number | null
  /** Its main switch. */
  head: string | null
  state: HostState | null
  since: number | null
  devices: number
  down: number
  downtime: boolean
  latency_ms: number | null
  on_backup: boolean
}

/** `GET /maps/{folder}/sites`. */
export interface SitesMap {
  id: number
  name: string
  drawing: SiteDrawing
  sites: SiteOnMap[]
  links: SiteLink[]
  /** The devices that links end at. */
  hosts: Array<{ id: number; name: string; site_id: number | null }>
  internet: MapLink[]
  now: number
}

export const useSitesMap = (folder: number | undefined) =>
  useQuery({
    enabled: folder !== undefined,
    queryKey: ['maps', folder, 'sites'],
    queryFn: ({ signal }) => api<SitesMap>('GET', `/maps/${folder}/sites`, undefined, signal),
    refetchInterval: 60_000,
    placeholderData: keepPreviousData,
    meta: LIVE,
  })

/** A circuit as a line of the map. */
const asLink = (c: SiteCircuit, now: number): MapLink => ({
  id: -c.id,
  a: { host_id: c.host_id, port_id: null, port: c.port, description: null, up: null },
  b: { host_id: null, port_id: null, port: null, description: null, up: null },
  basis: 'person',
  sources: [],
  state: c.state === 'up' || c.state === 'down' ? c.state : 'unknown',
  faded: false,
  speed_bps: c.speed_bps,
  forward_bps: c.out_bps,
  back_bps: c.in_bps,
  used: c.used,
  errors: null,
  read_at: c.used === null && c.in_bps === null ? null : now,
  last_seen: null,
  change_id: null,
  label: null,
  line: false,
  service: null,
  redundancy: null,
})

/** One link between two sites: a cable, a circuit, or both. */
export interface Way {
  link: MapLink
  circuit: SiteCircuit | undefined
}

/** What was ordered counts, not what the port could do. */
export function waysOf(l: SiteLink, now: number): Way[] {
  const cables = l.links.map((link) => {
    const circuit = l.circuits.find((c) => c.link_id === link.id)
    return { circuit, link: circuit ? { ...link, speed_bps: circuit.speed_bps ?? link.speed_bps, used: circuit.used ?? link.used } : link }
  })
  return [...cables, ...l.circuits.filter((c) => c.link_id === null).map((c) => ({ link: asLink(c, now), circuit: c }))]
}

export const linesOf = (l: SiteLink, now: number) => waysOf(l, now).map((w) => w.link)

/** A tunnel goes through some other line, mostly the internet. */
export const isTunnel = (l: MapLink) => l.sources.includes('vpn')

/** Those that carry the traffic: a backup counts only while it is in use, and
 * a tunnel where nothing else is known. */
function inUse(all: Way[], backup: boolean): Way[] {
  const lines = all.filter((w) => !isTunnel(w.link))
  const ways = lines.length > 0 ? lines : all
  const some = ways.filter((w) => (w.circuit?.used_for === 'backup') === backup)
  return some.length > 0 ? some : ways
}

export const milliseconds = (ms: number) => `${ms < 1 ? '<1' : Math.round(ms)} ms`

const ago = (since: number, now: number) => relative(new Date(since * 1000), new Date(now * 1000)).replace(/ ago$/, '')

/** The words of a link, the longest first: "200M · 43% · 6 ms". */
function wordsOf(links: MapLink[], look: LineLook, color: MapView['color'], ms: number | null, now: number): string[] {
  const latency = ms === null ? [] : [milliseconds(ms)]
  const used = links.flatMap((l) => (l.read_at !== null && now - l.read_at < STALE ? (l.used ?? []) : []))
  const simple = links.every((l) => l.state !== 'down' && l.basis !== 'worked_out' && !l.faded && l.label === null && !l.line)
  if (!simple || color !== 'use' || used.length === 0) return [[look.words[0], ...latency].filter(Boolean).join(' · '), ...look.words].filter(Boolean)
  const use = percent(Math.max(...used))
  const speed = speeds(links)
  return [[speed, use, ...latency], [speed, use], [use]].map((w) => w.filter(Boolean).join(' · '))
}

export interface SiteLook {
  icon: string
  name: string
  tone: Tone
  /** "br7-l3-01 · 24 devices". */
  what: string
  /** The link that it is reached by, the longest first. */
  link: string[]
  linkTone: LineLook['tone']
  /** All of it, on hover and for screen readers. */
  full: string
}

const WARNS: Array<LineLook['tone']> = ['warn', 'crit', 'unkn']

/** The site itself is down when its main switch is. */
export const siteIsDown = (s: SiteOnMap) => !s.downtime && (s.state === 'down' || s.state === 'unreachable')

function lookOf(s: SiteOnMap, line: (LineLook & { words: string[] }) | undefined, now: number): SiteLook {
  const name = nameOf(s)
  const what = [s.head, s.devices > 0 && count(s.devices, 'device')].filter(Boolean).join(' · ')
  const down = siteIsDown(s)
  const since = s.since === null ? '' : ` ${ago(s.since, now)}`
  const trouble = !s.downtime && (s.down > 0 || s.on_backup || (line !== undefined && WARNS.includes(line.tone)))
  const look: Pick<SiteLook, 'icon' | 'tone'> =
    s.downtime ? { icon: '☾', tone: 'muted' }
    : down ? { icon: '✕', tone: 'crit' }
    : trouble ? { icon: '▲', tone: 'warn' }
    : s.state === 'up' ? { icon: '✓', tone: 'ok' }
    : { icon: s.state ? HOST_STATES[s.state].icon : '', tone: 'muted' }
  const some = !down && !s.downtime && s.down > 0 ? `${s.down} of ${count(s.devices, 'device')} down` : ''
  const link = down ? [s.state === 'down' ? `down${since}` : 'unreachable'] : (line?.words ?? [])
  const words = s.on_backup && !down ? link.map((w) => `backup · ${w.replace(/^[^·%]+ · /, '')}`).concat('backup') : link
  return {
    ...look,
    name,
    what: some || what,
    link: words,
    linkTone: down ? 'crit' : s.on_backup ? 'warn' : (line?.tone ?? 'muted'),
    full: [name, s.label && s.name, s.downtime && 'in downtime', what, some, words[0]].filter(Boolean).join(', '),
  }
}

/** A line, and the links that it stands for. */
interface SiteLineLook extends LineLook {
  ways: Way[]
}

const pair = (a: number, b: number) => (a < b ? `${a} ${b}` : `${b} ${a}`)

/** How everything on the map looks right now. */
export function looksOf(map: SitesMap, color: MapView['color']) {
  const by = new Map(map.sites.map((s) => [s.id, s]))
  const links = new Map(map.links.map((l) => [pair(l.a, l.b), l]))
  const through = new Map(map.drawing.boxes.map((b) => [b.site, b.through]))
  /** The link of a pair, seen from the site that it leads to. */
  const line = (a: number, b: number): SiteLineLook | undefined => {
    const l = links.get(pair(a, b))
    if (!l) return undefined
    const far = by.get(through.get(a) === b ? a : through.get(b) === a ? b : -1)
    const used = inUse(waysOf(l, map.now), far?.on_backup ?? false)
    const own = used.map((w) => w.link)
    const look = lineLook(own, color, map.now)
    return { ...look, ways: used, words: wordsOf(own, look, color, far?.latency_ms ?? null, map.now) }
  }
  const sites = new Map(
    map.sites.map((s) => {
      const via = through.get(s.id)
      return [s.id, lookOf(s, via == null ? undefined : line(s.id, via), map.now)]
    }),
  )
  const lines = map.drawing.lines.map((l) => {
    const far = through.get(l.a) === l.b ? l.a : through.get(l.b) === l.a ? l.b : undefined
    const site = far === undefined ? undefined : by.get(far)
    const look = line(l.a, l.b) ?? { tone: 'muted' as const, dash: null, words: [], ways: [] }
    // What nobody can reach has no working link.
    if (site && siteIsDown(site)) return { ...look, tone: 'crit' as const, dash: 'broken' as const, words: sites.get(site.id)?.link ?? [] }
    return site?.on_backup ? { ...look, tone: 'warn' as const, words: sites.get(site.id)?.link ?? [] } : look
  })
  const outside = lineLook(map.internet, color, map.now)
  const internet = map.internet.length === 0 ? undefined : { ...outside, words: wordsOf(map.internet, outside, color, null, map.now) }
  return { sites, lines, internet }
}

/** Sites that need a look, the worst first. */
export function inTrouble(map: SitesMap, looks: Map<number, SiteLook>) {
  const rank = (s: SiteOnMap) => (looks.get(s.id)?.tone === 'crit' ? 0 : 1)
  return map.sites
    .filter((s) => ['crit', 'warn'].includes(looks.get(s.id)?.tone ?? ''))
    .sort((a, b) => rank(a) - rank(b) || nameOf(a).localeCompare(nameOf(b), 'en', { numeric: true }))
}

export interface End {
  /** The device, where it is known. */
  host: { id: number; name: string } | null
  port: string | null
  port_id: number | null
  site: SiteOnMap | undefined
}

/** A line of the table. */
export interface LinkRow {
  key: string
  state: { icon: string; word: string; tone: Tone; rank: number }
  site: SiteOnMap
  from: End
  to: End
  circuit: SiteCircuit | undefined
  link: MapLink
  used: number | null
  latency: number | null
}

function rowState(w: Way, s: SiteOnMap, first: boolean, now: number): LinkRow['state'] {
  if (s.downtime) return { icon: '☾', word: 'Downtime', tone: 'muted', rank: 3 }
  if (first && siteIsDown(s)) return s.state === 'down' ? { icon: '✕', word: `Down${s.since === null ? '' : ` ${ago(s.since, now)}`}`, tone: 'crit', rank: 0 } : { icon: '✕', word: 'Unreachable', tone: 'crit', rank: 0 }
  if (w.link.state === 'down') return { icon: '✕', word: 'Down', tone: 'crit', rank: 0 }
  if (w.circuit?.used_for === 'backup' && s.on_backup) return { icon: '▲', word: 'On backup', tone: 'warn', rank: 1 }
  const tone = lineLook([w.link], 'use', now).tone
  if (tone === 'warn' || tone === 'crit') return { icon: '▲', word: 'Busy', tone, rank: 1 }
  if (w.link.state === 'unknown') return { icon: '?', word: 'Not known', tone: 'muted', rank: 2 }
  return { icon: '✓', word: w.circuit?.used_for === 'backup' ? 'Up, backup' : 'Up', tone: 'ok', rank: 3 }
}

/** Every link between the sites: what needs a look first, then by name. */
export function rowsOf(map: SitesMap): LinkRow[] {
  const by = new Map(map.sites.map((s) => [s.id, s]))
  const hosts = new Map(map.hosts.map((h) => [h.id, h]))
  const through = new Map(map.drawing.boxes.map((b) => [b.site, b.through]))
  const rows = map.links.flatMap((l) => {
    const turned = through.get(l.b) === l.a
    const [near, far] = turned ? [l.b, l.a] : [l.a, l.b]
    const first = through.get(near) === far
    const [site, other] = [by.get(near), by.get(far)]
    if (!site) return []
    return waysOf(l, map.now).map((w): LinkRow => {
      const { link, circuit } = w
      const known = w.link.id > 0
      const end = (id: number | null, port: string | null, port_id: number | null, at: SiteOnMap | undefined): End => ({
        host: id === null ? null : (hosts.get(id) ?? (circuit?.host ? { id, name: circuit.host } : null)),
        port,
        port_id,
        site: at,
      })
      // A cable goes from the site with the lower id or the other way; its
      // ends are told apart by the devices, a circuit by where it is written
      // down.
      const own = known ? ownEnd(map, link, near) : circuit?.site_id === near ? link.a : link.b
      const rest = own === link.a ? link.b : link.a
      const fresh = link.read_at !== null && map.now - link.read_at < STALE && link.state !== 'down'
      return {
        key: known ? `link ${link.id}` : `circuit ${circuit?.id}`,
        state: rowState(w, site, first, map.now),
        site,
        from: end(own.host_id, own.port, own.port_id, site),
        to: end(rest.host_id, rest.port, rest.port_id, other),
        circuit,
        link,
        used: fresh ? link.used : null,
        latency: first ? site.latency_ms : null,
      }
    })
  })
  const order = (a: LinkRow, b: LinkRow) => a.state.rank - b.state.rank || nameOf(a.site).localeCompare(nameOf(b.site), 'en', { numeric: true })
  return rows.sort(order)
}

/** Which end of a cable is at a site. */
function ownEnd(map: SitesMap, link: MapLink, site: number) {
  return map.hosts.find((h) => h.id === link.a.host_id)?.site_id === site ? link.a : link.b
}

/** Rows about a site, a device or a circuit. */
export function rowsWith(rows: LinkRow[], words: string): LinkRow[] {
  const w = words.trim().toLowerCase()
  if (!w) return rows
  const has = (s: string | null | undefined) => s?.toLowerCase().includes(w)
  return rows.filter((r) => [r.from, r.to].some((e) => has(e.site && nameOf(e.site)) || has(e.site?.name) || has(e.host?.name)) || has(r.circuit?.name) || has(r.circuit?.provider))
}
