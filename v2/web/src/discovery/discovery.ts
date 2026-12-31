// Devices that scans found, and the scans. The server part:
// crates/sentinel-server/src/api/discovery.rs and found.rs.
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { modelText, versionText, type DeviceFacts } from '../devices/devices'
import type { HostKind } from '../host/host-kinds'
import { LIVE } from '../live/live'

interface Named<T = number> {
  id: T
  name: string
}

/** A check that a device gets when it is added. */
export interface FoundCheck {
  name: string
  kind: string
  params: Record<string, unknown>
}

export interface Found {
  id: number
  address: string
  addresses: string[]
  name: string
  dns_name: string | null
  netbios: string | null
  mac: string | null
  maker: string | null
  facts: DeviceFacts
  description: string | null
  /** Why it gives nothing over SNMP although it answers. */
  snmp: string | null
  ssh: string | null
  web: string | null
  kind: HostKind
  profile: Named<string> | null
  credential: Named | null
  services: string[]
  checks: FoundCheck[]
  via: string[]
  folder: Named
  scan: Named | null
  first_seen: number
  last_seen: number
  ignored: { at: number; by: string; why: string } | null
  /** Why a rule that matches it did not add it. */
  not_added: string | null
}

export interface Run {
  id: number
  state: 'waiting' | 'running' | 'done' | 'failed' | 'stopped'
  total: number
  done: number
  answered: number
  known: number
  found: number
  asked_by: string
  queued_at: number
  started_at: number | null
  ended_at: number | null
  error: string | null
}

export type Repeat = 'daily' | 'weekly' | 'hours'

export interface Scan {
  id: number
  name: string
  method: 'every' | 'neighbors'
  ranges: string[]
  exclusions: string[]
  addresses: number
  credentials: Array<Named & { kind: string }>
  policy: Named
  folder: Named | null
  rate: number
  repeat: Repeat | null
  at_time: string | null
  weekday: number | null
  every_hours: number | null
  /** It looks for TLS certificates too. */
  certificates: boolean
  next_at: number | null
  last_run: Run | null
}

export interface Policy extends Named {
  look_for: string[]
  watch: string[]
  scans: number
}

/** Something that a policy can look for. */
export interface Look {
  key: string
  name: string
  port: number
}

/** A rule that adds what scans find by itself. */
export interface Rule extends Named {
  enabled: boolean
  ranges: string[]
  maker: string
  name_like: string
  folder: Named | null
  daily_limit: number
  tell: Named | null
  /** In the last 24 hours. */
  added: number
}

/** A host that a rule added. */
export interface Added {
  rule: string
  host_id: number | null
  host: string
  address: string
  at: number
}

/** A TLS certificate that a scan found. */
export interface FoundCertificate {
  id: number
  address: string
  port: number
  host: Named | null
  watched: boolean
  name: string
  subject: string
  issuer: string
  names: string[]
  not_after: number
  key: string
  weak: string[]
  self_signed: boolean
  problem: string | null
  last_seen: number
}

export interface Changed {
  host_id: number
  host: string
  new: number
  gone: number
}

/** While a scan is on its way, its numbers move. */
const EVERY = 3_000
export const going = (s: Scan) => s.last_run?.state === 'waiting' || s.last_run?.state === 'running'

export const useFound = (ignored: boolean, enabled = true) =>
  useQuery({ enabled, queryKey: ['discovery', 'found', ignored], queryFn: ({ signal }) => api<Found[]>('GET', `/discovery/found?ignored=${ignored}`, undefined, signal), refetchInterval: 60_000 })

export function useScans(enabled = true) {
  const client = useQueryClient()
  return useQuery({
    enabled,
    queryKey: ['discovery', 'scans'],
    queryFn: async ({ signal }) => {
      const before = client.getQueryData<Scan[]>(['discovery', 'scans'])
      const scans = await api<Scan[]>('GET', '/discovery/scans', undefined, signal)
      // What a scan finds shows as soon as it is there.
      if (scans.some(going) || before?.some(going)) void client.invalidateQueries({ queryKey: ['discovery', 'found'] })
      return scans
    },
    refetchInterval: (q) => (q.state.data?.some(going) ? EVERY : 60_000),
  })
}

export const usePolicies = (enabled = true) => useQuery({ enabled, queryKey: ['discovery', 'policies'], queryFn: ({ signal }) => api<{ policies: Policy[]; looks: Look[] }>('GET', '/discovery/policies', undefined, signal), staleTime: 60_000 })

export const useRules = (enabled = true) => useQuery({ enabled, queryKey: ['discovery', 'auto-add'], queryFn: ({ signal }) => api<Rule[]>('GET', '/discovery/auto-add', undefined, signal) })

export const useAdded = (enabled = true) => useQuery({ enabled, queryKey: ['discovery', 'added'], queryFn: ({ signal }) => api<Added[]>('GET', '/discovery/added', undefined, signal), refetchInterval: 60_000 })

export const useCertificates = (enabled = true) => useQuery({ enabled, queryKey: ['discovery', 'certificates'], queryFn: ({ signal }) => api<FoundCertificate[]>('GET', '/discovery/certificates', undefined, signal), refetchInterval: 60_000 })

export const useChanged = () => useQuery({ queryKey: ['device-changes'], queryFn: ({ signal }) => api<Changed[]>('GET', '/devices/changes', undefined, signal), meta: LIVE })

export interface Wish {
  id: number
  name?: string
  folder_id?: number
  kind?: HostKind
  checks?: string[]
  tags?: Array<{ group_id: number; choice_id: number }>
  labels?: Record<string, string>
  settings?: Record<string, unknown>
  /** The hosts it is reached through. */
  parents?: number[]
}

export interface AddReply {
  added: Array<{ id: number; host: Named }>
  failed: Array<{ id: number; error: string }>
}

/** The server takes this many at once. */
const MOST = 100
export const inParts = <T,>(all: T[], most = MOST): T[][] => Array.from({ length: Math.ceil(all.length / most) }, (_, n) => all.slice(n * most, (n + 1) * most))

export function useAddFound() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: async (devices: Wish[]) => {
      const out: AddReply = { added: [], failed: [] }
      for (const part of inParts(devices)) {
        const r = await api<AddReply>('POST', '/discovery/found/add', { devices: part })
        out.added.push(...r.added)
        out.failed.push(...r.failed)
      }
      return out
    },
    onSettled: () => client.invalidateQueries(),
  })
}

export function useIgnore() {
  const client = useQueryClient()
  return useMutation({
    /** `why` left out: propose them again. */
    mutationFn: async ({ ids, why }: { ids: number[]; why?: string }) => {
      for (const part of inParts(ids)) await api('POST', `/discovery/found/${why === undefined ? 'restore' : 'ignore'}`, why === undefined ? { ids: part } : { ids: part, why })
    },
    onSettled: () => client.invalidateQueries({ queryKey: ['discovery'] }),
  })
}

/** Off the list until a scan finds them again. */
export function useRemoveFound() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: async (ids: number[]) => {
      let changed = 0
      for (const part of inParts(ids)) changed += (await api<{ changed: number }>('POST', '/discovery/found/remove', { ids: part })).changed
      return changed
    },
    onSettled: () => client.invalidateQueries({ queryKey: ['discovery'] }),
  })
}

/** What a device says it is, as far as it says anything. */
export function whatText(f: Pick<Found, 'facts' | 'web'> & Partial<Pick<Found, 'profile' | 'snmp' | 'ssh' | 'maker'>>): string {
  const says = [modelText(f.facts), versionText(f.facts)].filter(Boolean).join(' · ')
  if (says) return says
  if (f.profile) return f.profile.name
  if (f.web) return `Web page “${f.web}”`
  if (f.ssh) return `SSH ${f.ssh}`
  if (f.snmp) return 'Answers over SNMP, but gives no data'
  return f.maker ? `Network card by ${f.maker}` : ''
}

const VIA: Record<string, string> = { ping: 'Ping', ports: 'Ports', snmp: 'SNMP', lldp: 'LLDP', cdp: 'CDP', arp: 'ARP' }
export const viaText = (via: string[]) => via.map((v) => VIA[v] ?? v).join(', ')

/** `Ping, SSH`, or how many. */
export function checksText(checks: Array<{ name: string }>): string {
  if (checks.length === 0) return 'Nothing'
  return checks.length <= 3 ? checks.map((c) => c.name).join(', ') : `${checks.length} checks`
}

export const DAYS = ['Mondays', 'Tuesdays', 'Wednesdays', 'Thursdays', 'Fridays', 'Saturdays', 'Sundays']

export function whenText(s: Pick<Scan, 'repeat' | 'at_time' | 'weekday' | 'every_hours'>): string {
  if (s.repeat === 'hours') return s.every_hours === 1 ? 'Every hour' : `Every ${s.every_hours} h`
  if (s.repeat === 'daily') return `Daily ${s.at_time}`
  if (s.repeat === 'weekly') return `${DAYS[(s.weekday ?? 1) - 1] ?? ''} ${s.at_time}`
  return 'When started'
}

export const count = (n: number, one: string, many = `${one}s`) => (n === 1 ? `1 ${one}` : `${n.toLocaleString('en-US')} ${many}`)

/** How a run is or was, in a few words. */
export function runText(r: Run | null): string {
  if (!r) return 'Not run yet'
  const found = `${r.found.toLocaleString('en-US')} found, ${r.known.toLocaleString('en-US')} known`
  if (r.state === 'waiting') return 'Starting…'
  if (r.state === 'running') return `${r.done.toLocaleString('en-US')} of ${r.total.toLocaleString('en-US')} · ${found}`
  if (r.state === 'failed') return `Failed: ${r.error ?? 'no reason given'}`
  return r.state === 'stopped' ? `Stopped · ${found}` : found
}

/** Ranges as typed: on lines of their own, or with commas between. */
export const rangesIn = (text: string) => text.split(/[\s,;]+/).filter(Boolean)
