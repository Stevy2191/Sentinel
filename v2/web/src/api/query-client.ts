import { MutationCache, QueryCache, QueryClient } from '@tanstack/react-query'
import { isSignedOut, isTemporary } from './client'

export const ME_KEY = ['me'] as const

/** One cache for all server data. A 401 anywhere re-checks the session, and
 * the session gate then sends the user to sign in. */
export function createQueryClient(): QueryClient {
  const onError = (e: unknown, key?: readonly unknown[]) => {
    if (isSignedOut(e) && key?.[0] !== ME_KEY[0]) void client.invalidateQueries({ queryKey: ME_KEY })
  }
  const client: QueryClient = new QueryClient({
    queryCache: new QueryCache({ onError: (e, q) => onError(e, q.queryKey) }),
    mutationCache: new MutationCache({ onError: (e) => onError(e) }),
    defaultOptions: {
      queries: {
        staleTime: 15_000,
        retry: (count, e) => isTemporary(e) && count < 2,
      },
    },
  })
  return client
}
