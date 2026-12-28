import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

interface NamedHost {
  id: number
  name: string
}

export interface FoundParent {
  id: number
  host: NamedHost
  parent: NamedHost
  source: 'links' | 'traceroute'
  /** Null for a traceroute. */
  basis: 'both_ends' | 'person' | 'one_end' | 'worked_out' | null
  /** Unix seconds. */
  found_at: number
}

export interface FoundParents {
  /** Until Sentinel knows where it is plugged in it finds none. */
  place_known: boolean
  items: FoundParent[]
}

export const useFoundParents = (enabled = true) =>
  useQuery({ queryKey: ['hosts', 'found-parents'], queryFn: ({ signal }) => api<FoundParents>('GET', '/parents/found', undefined, signal), enabled })

/** What Sentinel has it from. */
export function reason(p: FoundParent): string {
  if (p.source === 'traceroute') return 'Traceroute goes through it'
  if (p.basis === 'one_end') return 'Only one of the two reports the link'
  if (p.basis === 'worked_out') return 'The switch has it in its MAC table'
  return 'The way to it is not certain'
}
