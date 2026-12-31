import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import { useMeetDevice } from '../own-credentials/meet-device'
import type { PageOf } from '../status/types'

/** How the nightly copy of a device is doing. */
export type CopyState = 'ok' | 'running' | 'waiting' | 'first_by_hand' | 'failing' | 'key_changed' | 'no_sign_in' | 'off'

export const COPY_WORDS: Record<CopyState, string> = {
  ok: 'Backed up',
  running: 'Running',
  waiting: 'Waiting',
  first_by_hand: 'Start by hand',
  failing: 'Failed',
  key_changed: 'Identity changed',
  no_sign_in: 'No sign-in',
  off: 'Off',
}

export interface DeviceCopy {
  host: { id: number; name: string }
  folder: string
  /** What it runs, such as `cisco_ios`; null when Sentinel cannot copy it. */
  system: string | null
  state: CopyState
  /** The last night it worked. */
  copied_at: string | null
  /** The last time anybody tried. */
  tried_at: string | null
  error: string | null
  changed_at: string | null
  versions: number
  /** Rules that count for it, and those it breaks. */
  rules: number
  broken: Array<{ id: number; name: string }>
}

export interface Version {
  id: number
  at: string
  /** The last time the device still had exactly this. */
  seen_at: string
  lines: number
  added: number
  removed: number
  first: boolean
}

export interface RuleResult {
  id: number
  name: string
  state: RuleState
  ok: boolean
  /** Lines that must not be there, with their numbers. */
  found: Array<{ line: number; text: string }>
  /** Lines that must be there and are not. */
  missing: string[]
}

export interface HostConfig extends DeviceCopy {
  latest: Version[]
  results: RuleResult[]
  key: HostKey | null
  /** What it shows now, if that is not the one we know. */
  new_key: HostKey | null
}

export interface HostKey {
  kind: string
  fingerprint: string
  since: string
}

export interface DiffLine {
  kind: 'same' | 'added' | 'removed'
  /** Line numbers before and after. */
  old: number | null
  new: number | null
  text: string
  /** Only what is blanked out is different. */
  secret?: boolean
}

export interface Hunk {
  /** The section it is in, such as `interface GigabitEthernet1/0/7`. */
  section: string | null
  lines: DiffLine[]
}

export interface Diff {
  from: Version | null
  to: Version
  hunks: Hunk[]
}

export interface Change extends Version {
  host: { id: number; name: string }
  /** The sections that changed, a few of them. */
  sections: string[]
}

export type RuleState = 'none' | 'warning' | 'critical'

export interface Rule {
  id: number
  name: string
  must: boolean
  /** One line each; with `must` all of them have to be there. */
  lines: string[]
  regex: boolean
  systems: string[]
  host_groups: Array<{ id: number; name: string }>
  state: RuleState
  enabled: boolean
  devices: number
  broken: number
}

/** Something is about to happen: look again soon. */
const busy = (state?: CopyState) => state === 'running' || state === 'waiting'

export const useCopies = () => useQuery({ queryKey: ['configs'], queryFn: ({ signal }) => api<DeviceCopy[]>('GET', '/configs', undefined, signal), refetchInterval: (q) => (q.state.data?.some((d) => busy(d.state)) ? 2_000 : 60_000) })

export const useHostConfig = (host: number, enabled = true) =>
  useQuery({
    queryKey: ['configs', 'host', host],
    queryFn: ({ signal }) => api<HostConfig>('GET', `/hosts/${host}/config`, undefined, signal),
    enabled,
    refetchInterval: (q) => (busy(q.state.data?.state) ? 1_500 : 60_000),
  })

export const useDiff = (host: number, to: number | undefined, from: number | undefined) =>
  useQuery({
    queryKey: ['configs', 'diff', host, to, from],
    queryFn: ({ signal }) => api<Diff>('GET', `/hosts/${host}/config/${to}/changes${from === undefined ? '' : `?from=${from}`}`, undefined, signal),
    enabled: to !== undefined,
    placeholderData: keepPreviousData,
  })

export const useText = (host: number, version: number | undefined) =>
  useQuery({
    queryKey: ['configs', 'text', host, version],
    queryFn: ({ signal }) => api<{ text: string }>('GET', `/hosts/${host}/config/${version}/text`, undefined, signal),
    enabled: version !== undefined,
    placeholderData: keepPreviousData,
  })

export const useChanges = (query: string) =>
  useQuery({ queryKey: ['configs', 'changes', query], queryFn: ({ signal }) => api<PageOf<Change>>('GET', `/configs/changes?${query}`, undefined, signal), placeholderData: keepPreviousData })

export const useRules = () => useQuery({ queryKey: ['configs', 'rules'], queryFn: ({ signal }) => api<Rule[]>('GET', '/configs/rules', undefined, signal) })

/** Copies one device now, also with one of your own credentials, or all of them. */
export function useCopyNow(host?: number) {
  const client = useQueryClient()
  const meet = useMeetDevice()
  return useMutation({
    mutationFn: (own_credential?: number) => (own_credential === undefined ? api('POST', host === undefined ? '/configs/copy' : `/hosts/${host}/config/copy`) : meet((device_key) => api('POST', `/hosts/${host}/config/copy`, { own_credential, device_key }))),
    onSuccess: () => client.invalidateQueries({ queryKey: ['configs'] }),
  })
}

/** "+3 −1". */
export const deltaText = (v: Pick<Version, 'added' | 'removed'>) => `+${v.added} −${v.removed}`
