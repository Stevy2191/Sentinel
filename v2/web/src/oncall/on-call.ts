import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

/** A stretch of time with one person on duty. */
export interface Duty {
  user_id: number
  /** Null: the account is gone. */
  name: string | null
  /** They cannot be told, so the whole group is. */
  absent: boolean
  starts_at: string
  ends_at: string
  /** They stand in for someone. */
  cover_id: number | null
}

export interface Rotation {
  group_id: number
  group: string
  /** The order of the turns. */
  people: number[]
  every_days: number
  /** "2026-12-28". */
  starts_on: string
  /** "08:00". */
  handover: string
  /** Null: the server's. */
  time_zone: string | null
  /** Now and next; the first one may not have begun. */
  plan: Duty[]
  covers: Duty[]
}

export interface OnCall {
  enabled: boolean
  rotations: Rotation[]
}

export const useOnCall = () => useQuery({ queryKey: ['on-call'], queryFn: ({ signal }) => api<OnCall>('GET', '/on-call', undefined, signal), refetchInterval: 60_000 })

/** Who is on duty now; null before the first turn. */
export const onDuty = (r: Rotation, now = Date.now()): Duty | null => r.plan.find((d) => Date.parse(d.starts_at) <= now && now < Date.parse(d.ends_at)) ?? null

/** "Every week", "Every 3 days". */
export function turnText(days: number): string {
  if (days === 1) return 'Every day'
  if (days === 7) return 'Every week'
  return days % 7 === 0 ? `Every ${days / 7} weeks` : `Every ${days} days`
}
