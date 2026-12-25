import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Severity } from '../host/host'
import { LIVE } from '../live/live'
import type { StateLook } from '../status/states'

export interface GroupMember {
  kind: 'circuit' | 'port' | 'host'
  id: number
  /** Null when it is on a device this person may not see. */
  name: string | null
  used_for: 'primary' | 'backup'
}

/** What backs each other up. */
export interface Group {
  id: number
  site_id: number
  name: string
  state: 'ok' | 'one_down' | 'on_backup' | 'all_down' | 'unknown'
  /** Unix seconds. */
  since: number
  members: Array<GroupMember & { host_id: number | null; state: 'up' | 'down' | 'off' | 'unknown'; in_use: boolean }>
  one_down: Severity | null
  on_backup: Severity | null
  all_down: Severity
  cuts_off: number | null
  service_id: number | null
}

export const useGroups = (site: number) => useQuery({ queryKey: ['redundancy', site], queryFn: ({ signal }) => api<Group[]>('GET', `/folders/${site}/redundancy`, undefined, signal), meta: LIVE, refetchInterval: 60_000 })

/** The group that a check of the kind `group` is about. */
export const useGroup = (id: number) => useQuery({ queryKey: ['redundancy', 'one', id], queryFn: ({ signal }) => api<Group>('GET', `/redundancy/${id}`, undefined, signal), meta: LIVE, refetchInterval: 60_000 })

export const MEMBER_STATES: Record<Group['members'][number]['state'], StateLook> = {
  up: { icon: '✓', word: 'UP', name: 'Up', tone: 'ok' },
  down: { icon: '▼', word: 'DOWN', name: 'Down', tone: 'crit' },
  off: { icon: '–', word: 'OFF', name: 'Turned off on the device', tone: 'muted' },
  unknown: { icon: '?', word: 'UNKNOWN', name: 'Its device does not answer', tone: 'unkn' },
}

export const GROUP_STATES: Record<Group['state'], StateLook> = {
  ok: { icon: '✓', word: 'ALL UP', name: 'Everything is up', tone: 'ok' },
  one_down: { icon: '▲', word: 'ONE DOWN', name: 'One is lost, a primary still works', tone: 'warn' },
  on_backup: { icon: '▲', word: 'ON BACKUP', name: 'No primary works, a backup does', tone: 'warn' },
  all_down: { icon: '✕', word: 'ALL DOWN', name: 'Nothing works', tone: 'crit' },
  unknown: { icon: '?', word: 'UNKNOWN', name: 'The devices do not answer', tone: 'unkn' },
}

export const memberName = (m: Pick<GroupMember, 'name'>) => m.name ?? 'On a device you may not see'

export interface GroupDraft {
  name: string
  members: GroupMember[]
  /** '' tells nobody. */
  one_down: string
  on_backup: string
  all_down: string
  cuts_off: string
}

export const groupDraft = (g?: Group): GroupDraft => ({
  name: g?.name ?? '',
  members: g?.members.map(({ kind, id, name, used_for }) => ({ kind, id, name, used_for })) ?? [],
  one_down: g ? (g.one_down ?? '') : 'warning',
  on_backup: g ? (g.on_backup ?? '') : 'warning',
  all_down: g?.all_down ?? 'high',
  cuts_off: String(g?.cuts_off ?? ''),
})

export const groupInput = (d: GroupDraft) => ({
  name: d.name,
  members: d.members.map(({ kind, id, used_for }) => ({ kind, id, used_for })),
  one_down: d.one_down || null,
  on_backup: d.on_backup || null,
  all_down: d.all_down,
  cuts_off: d.cuts_off === '' ? null : Number(d.cuts_off),
})

/** With one more, once. The first of it is what is normally used. */
export function withMember(all: GroupMember[], more: Omit<GroupMember, 'used_for'> & { used_for?: GroupMember['used_for'] }): GroupMember[] {
  if (all.some((m) => m.kind === more.kind && m.id === more.id)) return all
  return [...all, { ...more, used_for: more.used_for ?? (all.some((m) => m.used_for === 'primary') ? 'backup' : 'primary') }]
}
