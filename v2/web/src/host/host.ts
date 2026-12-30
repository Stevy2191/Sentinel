import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { HostKind } from './host-kinds'
import type { HostStatus, PageOf, ServiceStatus } from '../status/types'

export type CheckMode = 'icmp' | 'tcp' | 'agent' | 'none' | 'self'
export type OnOff = 'enabled' | 'disabled' | 'paused'

export interface HostLink {
  title: string
  url: string
}

/** What a person sets on a host. */
export interface HostFields {
  name: string
  kind: HostKind
  dns_name: string | null
  address: string | null
  addresses: string[]
  check_mode: CheckMode
  check_port: number | null
  check_target: 'address' | 'dns_name' | null
  notes: string
  links: HostLink[]
}

export interface Host extends HostFields {
  id: number
  folder_id: number
  folder_path: string[]
  site_id: number | null
  /** Made safe by the server. */
  notes_html: string
  state: OnOff
  state_note: string
  state_since: string
  web_link: string | null
}

export interface StateChange {
  id: number
  at: string
  /** Empty for the host check. */
  service: string
  service_id: number | null
  old_state: string | null
  state: string
  state_type: 'soft' | 'hard'
  output: string
}

export type Severity = 'information' | 'warning' | 'average' | 'high' | 'disaster'

export interface PastProblem {
  id: number
  service: string
  service_id: number | null
  trigger: string
  severity: Severity
  output: string
  opened_at: string
  closed_at: string | null
  close_note: string
  times_fired: number
  /** The problem that causes it: nobody is told about this one. */
  root_id: number | null
}

/** The open problems, and apart from them those that one of them causes. */
export function openProblems<P extends Pick<PastProblem, 'id' | 'closed_at' | 'root_id'>>(problems: P[]): { open: P[]; caused: P[] } {
  const all = problems.filter((p) => !p.closed_at)
  const here = new Set(all.map((p) => p.id))
  const isCaused = (p: P) => p.root_id !== null && here.has(p.root_id)
  return { open: all.filter((p) => !isCaused(p)), caused: all.filter(isCaused) }
}

/** A problem that began, or one that ended. */
export interface HostEvent<P> {
  at: string
  ended: boolean
  problem: P
}

/** The latest of what went wrong and what came right again, newest first.
 * What another problem caused is left out: that one says it. */
export function latestEvents<P extends Pick<PastProblem, 'id' | 'opened_at' | 'closed_at' | 'root_id'>>(problems: P[], most: number): HostEvent<P>[] {
  const here = new Set(problems.map((p) => p.id))
  return problems
    .filter((p) => p.root_id === null || !here.has(p.root_id))
    .flatMap((p) => [{ at: p.opened_at, ended: false, problem: p }, ...(p.closed_at ? [{ at: p.closed_at, ended: true, problem: p }] : [])])
    .sort((a, b) => Date.parse(b.at) - Date.parse(a.at))
    .slice(0, most)
}

export interface ConfigChange {
  id: number
  at: string
  actor: string
  object_type: 'host' | 'host_setting' | 'service'
  action: 'create' | 'update' | 'delete'
  name: string
  diff: Array<{ path: string; before: unknown; after: unknown }>
}

export function useHost(id: number, enabled = true) {
  return useQuery({ enabled, queryKey: ['host', id], queryFn: ({ signal }) => api<Host>('GET', `/hosts/${id}`, undefined, signal), meta: LIVE })
}

/** The host's row of the Hosts list: its state right now. */
export function useHostStatus(id: number) {
  return useQuery({
    queryKey: ['status', 'host', id],
    queryFn: ({ signal }) => api<PageOf<HostStatus>>('GET', `/status/hosts?host_id=${id}`, undefined, signal),
    select: (p) => p.items[0],
    meta: LIVE,
  })
}

/** All its services, the worst first. */
export function useHostServices(id: number) {
  return useQuery({
    queryKey: ['status', 'services', 'host', id],
    queryFn: ({ signal }) => api<PageOf<ServiceStatus>>('GET', `/status/services?host_id=${id}&limit=500`, undefined, signal),
    meta: LIVE,
  })
}

/** The latest problems of the host, or of one service (0: the host check),
 * open ones first. */
export function useProblems(host: number, service?: number) {
  const only = service === undefined ? '' : `&service_id=${service}`
  return useQuery({
    queryKey: ['host', host, 'problems', 'latest', service ?? 'all'],
    queryFn: ({ signal }) => api<PageOf<PastProblem>>('GET', `/hosts/${host}/problems?limit=100${only}`, undefined, signal),
    select: (p) => p.items,
    meta: LIVE,
  })
}

/** What to reach it by: its address, else its DNS name. */
export const reachBy = (h: Pick<Host, 'address' | 'dns_name'>) => h.address ?? h.dns_name

export const CHECK_MODES: Array<{ value: CheckMode; label: string }> = [
  { value: 'icmp', label: 'Ping' },
  { value: 'tcp', label: 'A port answers' },
  { value: 'none', label: 'No host check' },
]

/** "Ping 10.20.0.2" */
export function hostCheckText(h: Host): string {
  const target = h.check_target === 'dns_name' ? h.dns_name : h.address
  switch (h.check_mode) {
    case 'icmp':
      return `Ping ${target ?? ''}`.trim()
    case 'tcp':
      return `Port ${h.check_port ?? '?'} on ${target ?? '?'}`
    case 'agent':
      return 'The Sentinel agent reports in'
    case 'none':
      return 'None: only its services are checked'
    case 'self':
      return 'Sentinel checks itself every minute'
  }
}

/** A file Remote Desktop opens, on Windows and macOS. */
export const rdpFile = (target: string) => `full address:s:${target}\r\nprompt for credentials:i:1\r\n`

/** An IPv6 address in a link needs brackets. */
export const sshLink = (target: string) => `ssh://${target.includes(':') ? `[${target}]` : target}`

export const FIELDS: Record<string, string> = {
  name: 'name',
  kind: 'type',
  folder_id: 'folder',
  folder_path: 'folder',
  dns_name: 'DNS name',
  address: 'address',
  addresses: 'more addresses',
  check_mode: 'host check',
  check_port: 'host check port',
  check_target: 'host check target',
  notes: 'notes',
  links: 'links',
  state: 'state',
  state_note: 'reason',
  params: 'check settings',
}

const text = (v: unknown): string =>
  v === null || v === undefined || v === '' ? 'nothing' : typeof v === 'object' ? JSON.stringify(v) : String(v)

const folderText = (v: unknown) => (Array.isArray(v) && v.length > 0 ? v.join(' / ') : 'All hosts')

/** What changed, as short lines: "address: 10.20.0.2 → 10.20.0.3". */
export function changeLines(c: ConfigChange): string[] {
  if (c.action !== 'update') return []
  const skip = new Set(['notes_html', 'state_since', 'site_id', 'web_link'])
  // The path says which folder in names.
  if (c.diff.some((d) => d.path === 'folder_path')) skip.add('folder_id')
  return c.diff
    .filter((d) => !skip.has(d.path))
    .map((d) => {
      const [first = '', ...rest] = d.path.split('.')
      const name = [FIELDS[first] ?? first, ...rest].join(' ')
      const say = d.path === 'folder_path' ? folderText : text
      return `${name}: ${say(d.before)} → ${say(d.after)}`
    })
}
