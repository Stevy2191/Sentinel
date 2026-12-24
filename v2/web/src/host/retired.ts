import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

export interface RetiredHost {
  id: number
  name: string
  address: string | null
  dns_name: string | null
  site: string | null
  since: string
  /** Null: it never was. */
  up_seconds: number | null
  services: number
}

export const useRetired = (enabled = true) =>
  useQuery({ queryKey: ['hosts', 'retired'], queryFn: ({ signal }) => api<{ days: number; items: RetiredHost[] }>('GET', '/hosts/retired', undefined, signal), enabled })

/** "2 y", "4 mo", "12 d", "5 h": about how long, for long times. */
export function roughly(seconds: number): string {
  const days = Math.floor(seconds / 86_400)
  if (days >= 730) return `${Math.floor(days / 365)} y`
  if (days >= 60) return `${Math.floor(days / 30.44)} mo`
  if (days >= 1) return `${days} d`
  const hours = Math.floor(seconds / 3_600)
  return hours >= 1 ? `${hours} h` : 'Under 1 h'
}
