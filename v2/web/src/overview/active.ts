import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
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
