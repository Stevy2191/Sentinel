import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { DowntimePage } from '../downtime/downtime'
import { ahead, type Series } from '../downtime/series'
import { LIVE } from '../live/live'
import type { ProblemPage } from '../problems/problems'

const useProblems = (query: string, site: string) => {
  const path = `/problems?suppressed=false&symptoms=false&in_downtime=false&${query}${site && `&folder_id=${site}`}`
  return useQuery({ queryKey: ['problems', 'active', path], queryFn: ({ signal }) => api<ProblemPage>('GET', path, undefined, signal), meta: LIVE })
}

/** Problems nobody has taken, the worst first. */
export const useActiveProblems = (site: string) => useProblems('acked=false&own_first=true&limit=50', site)

/** How many are open, with those that somebody is on. */
export const useOpenProblems = (site: string) => useProblems('limit=1', site).data?.total

/** The problems that ended last. Symptoms ended with their cause, and planned
 * work is no fix. */
export function useFixed(site: string) {
  const path = `/problems?state=closed&symptoms=false&in_downtime=false&sort=closed&dir=desc&limit=50${site && `&folder_id=${site}`}`
  return useQuery({ queryKey: ['problems', 'fixed', path], queryFn: ({ signal }) => api<ProblemPage>('GET', path, undefined, signal), meta: LIVE })
}

/** The downtime that goes on, and what comes next. */
export const useAhead = (site: string) =>
  useQuery({
    queryKey: ['downtimes', 'ahead', site],
    queryFn: async ({ signal }) => {
      const [page, series] = await Promise.all([
        api<DowntimePage>('GET', `/downtimes?state=active,upcoming&single=true&limit=50${site && `&folder_id=${site}`}`, undefined, signal),
        api<Series[]>('GET', `/downtimes/series${site && `?folder_id=${site}`}`, undefined, signal),
      ])
      return ahead(page.items, series)
    },
    meta: LIVE,
  })
