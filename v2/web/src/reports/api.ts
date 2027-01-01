import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { Kind, Paper, Part, Setup } from './types'

/** A report that was made, as the list has it. */
export interface ReportRow {
  id: number
  kind: Kind
  title: string
  /** The days it covers, or when the incident began. */
  covers: string
  status: 'draft' | 'final'
  version: number
  made_at: string
  /** Null: made on its schedule. */
  made_by: string | null
  final_at: string | null
  sent_at: string | null
}

export interface FollowUp {
  id: number
  report: { id: number; title: string } | null
  text: string
  owner: string
  due: string | null
  ticket: string
  done_at: string | null
}

export interface Report extends ReportRow {
  paper: Paper
  parts: Part[]
  /** What people wrote: by part, or by `part/row/column`. */
  words: Record<string, string>
  cause: string | null
  problems: Array<{ id: number; title: string }>
  /** What its timeline can have. */
  entries: Entry[]
  /** The rows of its parts that can be changed, those left out too. */
  rows: Record<string, PartRow[]>
  /** What its chart can show. */
  values: Array<{ id: number; name: string }>
  follow_ups: FollowUp[]
  /** Earlier ones, the newest first. */
  versions: Array<{ version: number; final_at: string }>
  /** It goes to the people of its schedule once it is final. */
  send_after: boolean
  can_change: boolean
}

export interface PartRow {
  key: string
  text: string
  /** Left out of the report. */
  out: boolean
}

export interface Entry {
  key: string
  time: string
  text: string
  source: string
}

export interface SavedReport extends Setup {
  id: number
  next_at: string | null
  last_at: string | null
  last_report: number | null
  /** Whom it goes to, in words. */
  goes_to: string[]
  /** What it covers, in words. */
  about: string
  problem: string | null
}

const SET = ['name', 'kind', 'title', 'period', 'compare', 'covers', 'parts', 'look', 'schedule', 'users', 'emails', 'formats', 'review'] as const satisfies ReadonlyArray<keyof Setup>

/** What people set of a saved report: what the server takes back. */
export const setupOf = (r: SavedReport) => Object.fromEntries(SET.map((k) => [k, r[k]])) as unknown as Setup

/** Who can get a report: accounts with an email address. */
export const useRecipients = () => useQuery({ queryKey: ['reports', 'people'], queryFn: ({ signal }) => api<Array<{ id: number; name: string }>>('GET', '/reports/people', undefined, signal) })

export const useReports = () => useQuery({ queryKey: ['reports', 'list'], queryFn: ({ signal }) => api<ReportRow[]>('GET', '/reports', undefined, signal), meta: LIVE })
export const useSavedReports = () => useQuery({ queryKey: ['reports', 'saved'], queryFn: ({ signal }) => api<SavedReport[]>('GET', '/report-setups', undefined, signal), meta: LIVE })
export const useFollowUps = () => useQuery({ queryKey: ['reports', 'follow-ups'], queryFn: ({ signal }) => api<FollowUp[]>('GET', '/reports/follow-ups', undefined, signal), meta: LIVE })

/** What a person can say an incident came from. */
export const CAUSES = [
  { value: 'provider', label: 'Internet or phone provider' },
  { value: 'power', label: 'Power' },
  { value: 'cable', label: 'Cable or fiber' },
  { value: 'equipment', label: 'Equipment failure' },
  { value: 'software', label: 'Software' },
  { value: 'change', label: 'Change we made' },
  { value: 'capacity', label: 'Full or overloaded' },
  { value: 'security', label: 'Security' },
  { value: 'outside', label: 'Someone else’s service' },
  { value: 'other', label: 'Something else' },
]
