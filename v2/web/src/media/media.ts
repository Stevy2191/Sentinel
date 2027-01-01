// Media servers. The server part: crates/sentinel-server/src/media and
// api/media.rs.
import { useQuery } from '@tanstack/react-query'
import { parseTarget } from '../add/picks'
import type { Disk } from '../agents/server'
import { api } from '../api/client'
import type { Offer } from '../devices/devices'
import type { DeviceValue } from '../devices/ports'
import { LIVE } from '../live/live'
import { uptime } from '../system/health'

export interface MediaApp {
  id: string
  name: string
  /** Where its key is made, and which one is enough. */
  key: { before: string; permission: string; after: string }
  example: string
  /** The page of its own log with one level, from its address. */
  log: (level: 'error' | 'warning') => string
}

/** Those that Sentinel can read, in the order they are offered. */
export const APPS: [MediaApp, ...MediaApp[]] = [
  {
    id: 'silo',
    name: 'Silo',
    key: { before: 'In Silo, open Admin > Sign-in & Security > API Keys and make a key that is limited to', permission: 'admin:monitor:read', after: 'It can read, and change nothing.' },
    example: 'https://media.example.org',
    log: (level) => `admin/logs?level=${level === 'error' ? 'error' : 'warn'}`,
  },
]

/** Where to read its own log; `undefined` when it has no page for it. */
export function logUrl(media: Pick<HostMedia, 'app' | 'url'>, level: 'error' | 'warning'): string | undefined {
  const page = APPS.find((a) => a.id === media.app)?.log(level)
  return page && `${media.url.replace(/\/+$/, '')}/${page}`
}

/** What `/media/test` found. */
export interface MediaFound {
  ok: boolean
  message: string
  version: string | null
  read_only: boolean | null
  in_the_open: boolean
  missing: string[]
  offers: Offer[]
}

const about = (offers: Offer[], metric: string) => offers.filter((o) => o.params.metric === metric)

/** "3 libraries, up for 12 days" */
export function factsText(offers: Offer[]): string {
  const libraries = about(offers, 'media_titles').length
  const up = about(offers, 'media_uptime')[0]?.value
  return [libraries > 0 && `${libraries} ${libraries === 1 ? 'library' : 'libraries'}`, up != null && `up for ${uptime(up)}`].filter(Boolean).join(', ')
}

/** Those a person chooses from; the rest have a graph in any case. */
export const toChoose = (offers: Offer[]) => offers.filter((o) => o.recommend !== 'graph')

/** What to send for the chosen ones. The first check has the key. */
export const toMediaChecks = (offers: Offer[], token: string) => offers.map((o) => ({ kind: 'media' as const, name: o.name, params: o.params, secrets: o.params.part === 'answers' ? { token } : {} }))

/** Where the host is, and a name for it. */
export function hostOf(url: string): { address: string | null; dns_name: string | null; name: string } {
  const at = parseTarget(url)
  return { ...at, name: at.dns_name?.split('.')[0] ?? '' }
}

/** The media server of a host. Its numbers are among the host's values. */
export interface HostMedia {
  app: string
  /** Such as `Silo`. */
  name: string
  url: string
  /** The check of whether it answers. */
  service_id: number
  /** When it was read last (Unix seconds). */
  read_at: number | null
  disks: Disk[]
}

/** `null` for a host without a media server. */
export const useMedia = (host: number, enabled: boolean) =>
  useQuery({ enabled, queryKey: ['host', host, 'media'], queryFn: ({ signal }) => api<HostMedia | null>('GET', `/hosts/${host}/media`, undefined, signal), meta: LIVE })

/** Older than this next to the newest, it is of something that is gone (seconds). */
const STALE = 1800

/** By name: what is still there of these metrics. */
function byName(values: DeviceValue[], metrics: string[]): Array<{ name: string; of: (metric: string) => DeviceValue | undefined }> {
  const all = values.filter((v) => metrics.includes(v.metric))
  const newest = Math.max(...all.map((v) => v.at))
  const there = all.filter((v) => newest - v.at < STALE)
  const names = [...new Set(there.map((v) => v.instance))].sort((a, b) => a.localeCompare(b, 'en', { numeric: true }))
  return names.map((name) => ({ name, of: (metric) => there.find((v) => v.instance === name && v.metric === metric) }))
}

export interface Library {
  name: string
  titles: number | null
  added: number | null
}

export const librariesOf = (values: DeviceValue[]): Library[] =>
  byName(values, ['media_titles', 'media_added']).map(({ name, of }) => ({ name, titles: of('media_titles')?.value ?? null, added: of('media_added')?.value ?? null }))

/** PostgreSQL, Redis and the nodes: a word, and a number that goes with it. */
export interface Part {
  name: string
  state: string
  more: string
}

export const partsOf = (values: DeviceValue[]): Part[] =>
  byName(values, ['media_part_state', 'media_part_ms']).map(({ name, of }) => {
    const ms = of('media_part_ms')?.value
    const state = of('media_part_state')?.text ?? 'unknown'
    return { name, state, more: ms != null && state === 'running' ? `${ms < 10 ? Math.round(ms * 10) / 10 : Math.round(ms)} ms` : '' }
  })

export const nodesOf = (values: DeviceValue[]): Part[] =>
  byName(values, ['media_node_state', 'media_node_jobs']).map(({ name, of }) => {
    const jobs = of('media_node_jobs')?.value
    return { name, state: of('media_node_state')?.text ?? 'unknown', more: jobs ? `${jobs} ${jobs === 1 ? 'job' : 'jobs'}` : '' }
  })
