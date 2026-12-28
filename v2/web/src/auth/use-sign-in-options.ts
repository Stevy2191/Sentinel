import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

/** What the server says to people who are not signed in yet: ways to sign in, and whether the eye moves. */
export const useSignInOptions = () =>
  useQuery({
    queryKey: ['sign-in-options'],
    queryFn: ({ signal }) => api<{ microsoft: boolean; eye: boolean }>('GET', '/auth/options', undefined, signal),
    retry: false,
    staleTime: 60_000,
  }).data
