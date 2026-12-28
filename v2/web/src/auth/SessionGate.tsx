import { useQuery } from '@tanstack/react-query'
import { Navigate, Outlet, useLocation } from 'react-router'
import { api, isSignedOut } from '../api/client'
import { ME_KEY } from '../api/query-client'
import type { Me, SetupStatus } from '../api/types'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { LiveProvider } from '../live/LiveProvider'
import { PrefsProvider } from '../prefs/PrefsProvider'
import { MeContext } from './session'
import { MeetDeviceProvider } from '../own-credentials/MeetDeviceProvider'
import { StepUpProvider } from './StepUpProvider'

/** Lets signed-in users through; everyone else goes to sign-in, or to
 * first-run setup on a new server. */
export function SessionGate() {
  const location = useLocation()
  const me = useQuery({ queryKey: ME_KEY, queryFn: ({ signal }) => api<Me>('GET', '/auth/me', undefined, signal) })
  const signedOut = isSignedOut(me.error)
  const setup = useQuery({
    queryKey: ['setup'],
    queryFn: ({ signal }) => api<SetupStatus>('GET', '/setup', undefined, signal),
    enabled: signedOut,
  })

  if (signedOut) {
    if (setup.data) {
      const here = location.pathname + location.search + location.hash
      return setup.data.step === 'account' ? (
        <Navigate to="/setup" replace />
      ) : (
        <Navigate to={here === '/' ? '/login' : `/login?next=${encodeURIComponent(here)}`} replace />
      )
    }
    if (setup.error) return <ErrorState error={setup.error} what="Sentinel" onRetry={() => void setup.refetch()} full />
    return <Loading full />
  }
  if (me.data) {
    if (me.data.user.must_change_password && location.pathname !== '/new-password') return <Navigate to="/new-password" replace />
    return (
      <MeContext.Provider value={me.data}>
        <PrefsProvider stored={me.data.preferences} server={me.data.server}>
          <StepUpProvider>
            <MeetDeviceProvider>
              <LiveProvider>
                <Outlet />
              </LiveProvider>
            </MeetDeviceProvider>
          </StepUpProvider>
        </PrefsProvider>
      </MeContext.Provider>
    )
  }
  if (me.error) return <ErrorState error={me.error} what="Sentinel" onRetry={() => void me.refetch()} full />
  return <Loading full />
}
