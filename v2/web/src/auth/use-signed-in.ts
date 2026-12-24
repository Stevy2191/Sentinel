import { useQueryClient } from '@tanstack/react-query'
import { useNavigate } from 'react-router'
import { api } from '../api/client'
import { ME_KEY } from '../api/query-client'
import type { Me, SetupStatus } from '../api/types'
import { tellEye } from './eye-moods'
import { safeNext } from './session'

/** Goes on after signing in: to `next`, or the page they start on. */
export function useSignedIn(): (next: string | null) => Promise<void> {
  const client = useQueryClient()
  const navigate = useNavigate()
  return async (next) => {
    tellEye('in')
    await client.resetQueries({ queryKey: ME_KEY })
    // The first admin who left halfway goes back to the rest of setup.
    const setup = await api<SetupStatus>('GET', '/setup').catch(() => null)
    let to = '/setup'
    if (setup?.step !== 'continue') {
      const me = next === null ? await client.fetchQuery({ queryKey: ME_KEY, queryFn: () => api<Me>('GET', '/auth/me') }).catch(() => null) : null
      to = safeNext(next ?? me?.preferences.start_page ?? null)
    }
    await navigate(to, { replace: true })
  }
}
