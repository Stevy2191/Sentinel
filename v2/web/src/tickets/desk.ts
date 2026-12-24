import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { emptyCondition, type Condition } from '../alerts/actions'
import type { ChannelState } from '../alerts/channels'
import type { Severity } from '../host/host'
import { LIVE } from '../live/live'

/** A department or person at the desk. */
export interface Choice {
  id: string
  name: string
}

export interface Place {
  department: Choice
  /** Null: nobody yet. */
  assignee: Choice | null
  fields: FieldValue[]
}

/** A field of a ticket and what goes into it. */
export interface FieldValue {
  id: string
  name: string
  value: string
}

/** The fields people fill in, and what recent tickets had in them; '': nothing. */
export interface UsedFields {
  fields: Choice[]
  used: string[][]
}

/** What people set. */
export interface DeskSettings {
  enabled: boolean
  organization: Choice | null
  contact_email: string
  open_status: string
  closed_status: string
  /** Tickets this severe wait for the fix; null: none does. */
  wait_from: Severity | null
  reuse_hours: number
  routes: Array<{ when: Condition; to: Place }>
  otherwise: Place | null
  /** On every ticket, unless its rule fills in the same field. */
  fields: FieldValue[]
}

export interface Desk extends DeskSettings {
  connected: boolean
  data_center: string | null
  client_id: string | null
  scopes: string
  not_ready: string | null
  paused_until: string | null
  last_error: string | null
}

export const DESK = ['ticketing']
export const useDesk = () => useQuery({ queryKey: DESK, queryFn: ({ signal }) => api<Desk>('GET', '/ticketing', undefined, signal) })

/** Lists come from Zoho, so they are not asked for again all the time. */
export const useDeskList = (path: string, enabled = true) =>
  useQuery({ queryKey: [...DESK, 'list', path], queryFn: ({ signal }) => api<Choice[]>('GET', `/ticketing/${path}`, undefined, signal), enabled, staleTime: 300_000, retry: false })

export const useDeskFields = (department: string) =>
  useQuery({ queryKey: [...DESK, 'fields', department], queryFn: ({ signal }) => api<UsedFields>('GET', `/ticketing/departments/${department}/fields`, undefined, signal), enabled: department !== '', staleTime: 300_000, retry: false })

/** "Main Category: Network, Type: Incident". */
export const fieldsText = (all: FieldValue[]) => all.map((f) => `${f.name || f.id}: ${f.value}`).join(', ')

/** The fields with one changed; an empty value takes it out. */
export function withField(all: FieldValue[], field: FieldValue): FieldValue[] {
  if (field.value === '') return all.filter((f) => f.id !== field.id)
  return all.some((f) => f.id === field.id) ? all.map((f) => (f.id === field.id ? field : f)) : [...all, field]
}

/** What a field can hold: first what tickets had together with the other
 *  values that are chosen, then the rest. */
export function choices({ fields, used }: UsedFields, chosen: FieldValue[], id: string): { together: string[]; others: string[] } {
  const at = (field: string) => fields.findIndex((f) => f.id === field)
  const column = at(id)
  if (column < 0) return { together: [], others: [] }
  const rest = chosen.filter((c) => c.id !== id && at(c.id) >= 0).map((c) => [at(c.id), c.value] as const)
  const values = (rows: string[][]) => [...new Set(rows.map((r) => r[column] ?? '').filter(Boolean))].sort((a, b) => a.localeCompare(b))
  const together = values(used.filter((r) => rest.every(([i, v]) => r[i] === v)))
  return { together, others: values(used).filter((v) => !together.includes(v)) }
}

export function deskState(d: Desk): ChannelState {
  if (!d.connected) return { kind: 'plain', icon: '–', word: 'not set up' }
  if (!d.enabled) return { kind: 'plain', icon: '–', word: 'off' }
  if (d.not_ready) return { kind: 'warn', icon: '▲', word: 'not finished' }
  if (d.last_error) return { kind: 'warn', icon: '▲', word: 'trouble' }
  return { kind: 'ok', icon: '✓', word: 'ok' }
}

export const DATA_CENTERS = [
  { value: 'us', label: 'United States (zoho.com)' },
  { value: 'eu', label: 'Europe (zoho.eu)' },
  { value: 'in', label: 'India (zoho.in)' },
  { value: 'au', label: 'Australia (zoho.com.au)' },
  { value: 'ca', label: 'Canada (zohocloud.ca)' },
  { value: 'jp', label: 'Japan (zoho.jp)' },
  { value: 'cn', label: 'China (zoho.com.cn)' },
  { value: 'sa', label: 'Saudi Arabia (zoho.sa)' },
  { value: 'sg', label: 'Singapore (zoho.sg)' },
  { value: 'ae', label: 'United Arab Emirates (zoho.ae)' },
]

export const NOWHERE: Place = { department: { id: '', name: '' }, assignee: null, fields: [] }
export const newRoute = () => ({ when: emptyCondition('tag'), to: NOWHERE })

/** Only what people set, as the API takes it. */
export function deskInput(d: DeskSettings): DeskSettings {
  const { enabled, organization, contact_email, open_status, closed_status, wait_from, reuse_hours, routes, otherwise, fields } = d
  return { enabled, organization, contact_email, open_status, closed_status, wait_from, reuse_hours, routes, otherwise, fields }
}

/** The ticket Sentinel opened for a problem, as the desk has it. */
export interface ProblemTicket {
  state: 'new' | 'open' | 'on_hold' | 'closed' | 'gone' | 'failed' | 'canceled'
  number: string | null
  status: string | null
  assignee: string | null
  waits_for_fix: boolean
}

export const useTicketState = (problem: number, enabled = true) =>
  useQuery({ queryKey: ['problems', 'ticket', problem], queryFn: ({ signal }) => api<{ ticket: ProblemTicket | null; can_open: boolean }>('GET', `/problems/${problem}/ticket`, undefined, signal), enabled, meta: LIVE })

/** "Open, Alex Kim". */
export function ticketText(t: ProblemTicket): string {
  if (t.state === 'gone') return 'deleted or merged there'
  return [t.status, t.assignee].filter(Boolean).join(', ')
}
