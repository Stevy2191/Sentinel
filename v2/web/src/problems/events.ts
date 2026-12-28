import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { ProblemEvent } from './problems'

/** A problem's timeline, oldest first. */
export function useEvents(problem: number) {
  return useQuery({
    queryKey: ['problems', 'events', problem],
    queryFn: ({ signal }) => api<ProblemEvent[]>('GET', `/problems/${problem}/events`, undefined, signal),
    meta: LIVE,
  })
}
