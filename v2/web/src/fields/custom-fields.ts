import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export type Holds = 'text' | 'choice' | 'date'
export type ShownOn = 'all' | 'devices' | 'web'

/** `GET /custom-fields`. */
export interface CustomField {
  id: number
  name: string
  holds: Holds
  choices: string[]
  shown_on: ShownOn
  /** A date's reminder; null for none. */
  warn_days: number | null
  high_days: number | null
  hosts: number
  filled: number
}

/** `GET /hosts/{id}/custom-fields`. */
export interface HostField {
  field_id: number
  name: string
  holds: Holds
  choices: string[]
  /** A date is "2027-03-01". */
  value: string | null
}

export const useCustomFields = () => useQuery({ queryKey: ['custom-fields'], queryFn: ({ signal }) => api<CustomField[]>('GET', '/custom-fields', undefined, signal) })

export const HOLDS: Array<{ value: Holds; label: string }> = [
  { value: 'text', label: 'Text' },
  { value: 'choice', label: 'One of a list' },
  { value: 'date', label: 'Date' },
]

export const SHOWN_ON: Array<{ value: ShownOn; label: string }> = [
  { value: 'all', label: 'All hosts' },
  { value: 'devices', label: 'Devices and servers' },
  { value: 'web', label: 'Websites and domains' },
]

/** "60 and 14 days before". */
export function reminderText(f: Pick<CustomField, 'warn_days' | 'high_days'>): string | null {
  if (f.warn_days === null || f.high_days === null) return null
  if (f.high_days === f.warn_days) return `${f.warn_days} ${f.warn_days === 1 ? 'day' : 'days'} before`
  return f.high_days === 0 ? `${f.warn_days} ${f.warn_days === 1 ? 'day' : 'days'} before, and on the day` : `${f.warn_days} and ${f.high_days} days before`
}

/** "2027-03-01" as "Mar 1, 2027": a day, the same everywhere. */
export function dayText(day: string): string {
  const at = new Date(`${day}T00:00:00Z`)
  return Number.isNaN(at.getTime()) ? day : at.toLocaleDateString('en-US', { timeZone: 'UTC', year: 'numeric', month: 'short', day: 'numeric' })
}

/** A choice being edited; `was` is its stored name. */
export interface ChoiceRow {
  row: number
  was: string | null
  name: string
}

/** The choices to save. Empty rows are ones nobody filled in. */
export const choicesToSave = (rows: ChoiceRow[]) => rows.filter((r) => r.name.trim() !== '').map((r) => ({ name: r.name.trim(), was: r.was }))
