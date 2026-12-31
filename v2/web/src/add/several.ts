// Adding many hosts from a list: reading it, looking at each, and grouping
// what is alike. The server part: crates/sentinel-server/src/api/several.rs.
import type { DeviceFacts } from '../devices/devices'
import type { FoundCheck } from '../discovery/discovery'
import type { HostKind } from '../host/host-kinds'
import { metricName } from '../status/graph'

interface Named<T = number> {
  id: T
  name: string
}

/** One host of the list, as the server read it. */
export interface Line {
  line: number
  name: string | null
  address: string | null
  dns_name: string | null
  folder: Named | null
  labels: Record<string, string>
  host: Named | null
  error: string | null
}

export interface Looked {
  result: 'found' | 'silent' | 'unknown'
  message: string
  address: string | null
  name: string | null
  kind: HostKind
  profile: Named<string> | null
  facts: DeviceFacts
  /** Why it gives nothing over SNMP although it answers. */
  snmp: string | null
  web: string | null
  credential: Named | null
  checks: FoundCheck[]
  check_port: number | null
}

/** A host on its way in. */
export interface Row extends Line {
  key: number
  /** Null until it was looked at. */
  seen: Looked | null
  /** Looking at it failed altogether. */
  failed: string | null
  /** What a person changed. */
  typed: { name?: string; kind?: HostKind; folder?: number; without?: string[] }
  /** Added although nothing answers. */
  anyway: boolean
  /** Why it was refused. */
  refused: string | null
}

export const rowsOf = (lines: Line[]): Row[] => lines.map((l, key) => ({ ...l, key, seen: null, failed: null, typed: {}, anyway: false, refused: null }))

/** What to look at: the address, else the name. */
export const targetOf = (r: Row) => r.address ?? r.dns_name ?? ''

/** Those to look at: no mistakes, and no hosts already. */
export const toLook = (r: Row) => !r.error && !r.host

const PING: FoundCheck = { name: 'Ping', kind: 'icmp', params: {} }
export const checksOf = (r: Row): FoundCheck[] => (r.anyway ? [PING] : (r.seen?.checks ?? []))
export const chosenOf = (r: Row): FoundCheck[] => checksOf(r).filter((c) => !r.typed.without?.includes(c.name))
export const nameOf = (r: Row) => r.typed.name ?? r.name ?? r.seen?.name ?? targetOf(r)
export const kindOf = (r: Row): HostKind => r.typed.kind ?? r.seen?.kind ?? 'device'
export const folderOf = (r: Row, usual: number) => r.typed.folder ?? r.folder?.id ?? usual

/** It goes in when the list is saved. */
export const goes = (r: Row) => toLook(r) && (r.seen?.result === 'found' || r.anyway)

export interface Group {
  key: string
  title: string
  rows: Row[]
}

/** Hosts that are alike: of the same profile, or without SNMP. The largest
 * group comes first, those that say little come last. */
export function groupsOf(rows: Row[]): Group[] {
  const all = new Map<string, Group>()
  for (const r of rows.filter(goes)) {
    const p = r.anyway ? null : r.seen?.profile
    const key = p?.id ?? (r.anyway ? '-silent' : '-quiet')
    const title = p?.name ?? (r.anyway ? 'Did not answer' : 'No answer over SNMP')
    const group = all.get(key) ?? { key, title, rows: [] }
    group.rows.push(r)
    all.set(key, group)
  }
  const last = (g: Group) => ['-quiet', '-silent'].indexOf(g.key)
  return [...all.values()].sort((a, b) => last(a) - last(b) || b.rows.length - a.rows.length || a.title.localeCompare(b.title))
}

export interface GroupCheck {
  key: string
  title: string
  /** How many hosts of the group have it, and on how many it is chosen. */
  hosts: number
  on: number
}

/** The checks of many hosts as one choice each: all temperatures are one. */
function sortOf(c: FoundCheck): { key: string; title: string } {
  const metric = c.kind === 'snmp' && typeof c.params.metric === 'string' ? c.params.metric : null
  return metric ? { key: `snmp ${metric}`, title: metricName({ metric, instance: '' }) } : { key: `${c.kind} ${c.name}`, title: c.name }
}

export function groupChecks(rows: Row[]): GroupCheck[] {
  const out = new Map<string, GroupCheck>()
  for (const r of rows) {
    const chosen = new Set(chosenOf(r))
    const own = new Map<string, { title: string; on: boolean }>()
    for (const c of checksOf(r)) {
      const { key, title } = sortOf(c)
      own.set(key, { title, on: chosen.has(c) || !!own.get(key)?.on })
    }
    for (const [key, { title, on }] of own) {
      const g = out.get(key) ?? { key, title, hosts: 0, on: 0 }
      out.set(key, { ...g, hosts: g.hosts + 1, on: g.on + Number(on) })
    }
  }
  return [...out.values()]
}

/** A row with one sort of check taken in or left out. */
export function withSort(r: Row, key: string, on: boolean): Row {
  const names = checksOf(r)
    .filter((c) => sortOf(c).key === key)
    .map((c) => c.name)
  const rest = (r.typed.without ?? []).filter((n) => !names.includes(n))
  return { ...r, typed: { ...r.typed, without: on ? rest : [...rest, ...names] } }
}

/** What to send to add it. */
export function toHost(r: Row, usual: number) {
  const services = chosenOf(r)
  const port = r.anyway ? null : (r.seen?.check_port ?? null)
  return {
    folder_id: folderOf(r, usual),
    name: nameOf(r).trim(),
    kind: kindOf(r),
    address: r.address,
    dns_name: r.dns_name,
    check_mode: port ? 'tcp' : 'icmp',
    check_port: port,
    // Without a check that uses it, it would only be a setting to wonder about.
    credential_id: services.some((s) => s.kind === 'snmp') ? r.seen?.credential?.id : undefined,
    services,
    labels: r.labels,
  }
}

/** Names that two of them would get. */
export function twice(rows: Row[]): ReadonlySet<string> {
  const seen = new Set<string>()
  const out = new Set<string>()
  for (const r of rows.filter(goes)) {
    const name = nameOf(r).trim().toLowerCase()
    if (seen.has(name)) out.add(name)
    seen.add(name)
  }
  return out
}

export const TEMPLATE = 'name,address,site,labels\r\ncore-sw-01,10.20.0.2,HQ,role:core\r\nsrv-01,srv-01.example.org,HQ,\r\n'

/** Runs `job` on all of them, so many at once. */
export async function each<T>(all: T[], atOnce: number, job: (one: T) => Promise<void>): Promise<void> {
  const left = [...all]
  const work = async () => {
    for (let one = left.shift(); one !== undefined; one = left.shift()) await job(one)
  }
  await Promise.all(Array.from({ length: atOnce }, work))
}
