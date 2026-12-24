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
  category: string | null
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

export const NOWHERE: Place = { department: { id: '', name: '' }, assignee: null, category: null }
export const newRoute = () => ({ when: emptyCondition('tag'), to: NOWHERE })

/** Only what people set, as the API takes it. */
export function deskInput(d: DeskSettings): DeskSettings {
  const { enabled, organization, contact_email, open_status, closed_status, wait_from, reuse_hours, routes, otherwise } = d
  return { enabled, organization, contact_email, open_status, closed_status, wait_from, reuse_hours, routes, otherwise }
}

/** The ticket Sentinel opened for a problem, as the desk has it. */
export interface ProblemTicket {
  state: 'new' | 'open' | 'on_hold' | 'closed' | 'gone' | 'failed' | 'canceled'
  number: string | null
  status: string | null
  assignee: string | null
  waits_for_fix: boolean
}

export const useTicketState = (problem: number) =>
  useQuery({ queryKey: ['problems', 'ticket', problem], queryFn: ({ signal }) => api<{ ticket: ProblemTicket | null; can_open: boolean }>('GET', `/problems/${problem}/ticket`, undefined, signal), meta: LIVE })

/** "Open, Alex Kim". */
export function ticketText(t: ProblemTicket): string {
  if (t.state === 'gone') return 'deleted or merged there'
  return [t.status, t.assignee].filter(Boolean).join(', ')
}
