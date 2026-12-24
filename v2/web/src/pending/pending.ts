import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { AuditEntry } from '../audit/audit'
import { actionText } from '../audit/audit'
import { settingName, settingText } from '../inventory/settings'

/** A change that waits (`WaitingView` in api/changes.rs). */
export interface Waiting {
  id: number
  /** Unix seconds. */
  at: number
  by: string
  by_kind: string
  mine: boolean
}

export interface PendingPlan {
  changes: Array<Waiting & { entries: AuditEntry[]; more: number; why: string | null }>
  hosts: Array<{ host_id: number; name: string; settings: Array<{ check?: string | null; key: string; before: unknown; after: unknown }> }>
  hosts_changed: number
  based_on: string
}

export const PENDING = ['pending-changes'] as const

export const usePending = () =>
  useQuery({
    queryKey: [...PENDING, 'list'],
    queryFn: ({ signal }) => api<Waiting[]>('GET', '/pending-changes', undefined, signal),
    refetchInterval: 60_000,
  })

const WILL: Record<string, string> = { Added: 'Add', Changed: 'Change', Deleted: 'Delete' }

/** What the audit log will call "Added rule", before it is done. */
export const willText = (e: AuditEntry) => (e.action === 'host_bulk_edit.update' ? 'Change host' : actionText(e)).replace(/^\w+/, (verb) => WILL[verb] ?? verb)

export const becomesText = (s: PendingPlan['hosts'][number]['settings'][number]) => `${s.check ? `${s.check}, ` : ''}${settingName(s.key)}: ${settingText(s.key, s.before)} → ${settingText(s.key, s.after)}`
