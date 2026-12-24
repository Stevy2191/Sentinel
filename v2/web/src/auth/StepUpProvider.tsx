import { useCallback, useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'
import type { MfaStatus } from '../api/types'
import { ErrorState } from '../feedback/ErrorState'
import { Loading } from '../feedback/Loading'
import { Modal } from '../ui'
import { ConfirmWithMicrosoft } from './ConfirmWithMicrosoft'
import { SecondStepForm } from './SecondStepForm'
import { StepUpContext, type StepUp } from './step-up'

interface Waiting {
  confirmed: () => void
  cancelled: () => void
}

/** Holds the "confirm it is you" dialog for sensitive actions. */
export function StepUpProvider({ children }: { children: ReactNode }) {
  const [waiting, setWaiting] = useState<Waiting | null>(null)

  const guard = useCallback(async (request: () => Promise<unknown>) => {
    try {
      return await request()
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'mfa_step_up_required')) throw e
    }
    await new Promise<void>((resolve, reject) =>
      setWaiting({ confirmed: resolve, cancelled: () => reject(new Error('Nothing changed, because you did not confirm it is you.')) }),
    )
    return request()
  }, []) as StepUp

  return (
    <StepUpContext.Provider value={guard}>
      {children}
      <Modal
        open={waiting !== null}
        onClose={() => {
          // Also runs after a confirmation; then there is nothing to cancel.
          waiting?.cancelled()
          setWaiting(null)
        }}
        title="Confirm it’s you"
        description="This is a sensitive change, so Sentinel asks for your second step again."
        size="sm"
      >
        <ConfirmForm
          onDone={() => {
            waiting?.confirmed()
            setWaiting(null)
          }}
        />
      </Modal>
    </StepUpContext.Provider>
  )
}

/** Asks for a second step this account has. */
function ConfirmForm({ onDone }: { onDone: () => void }) {
  const mfa = useQuery({ queryKey: ['step-up', 'mfa'], queryFn: ({ signal }) => api<MfaStatus>('GET', '/auth/mfa', undefined, signal), gcTime: 0 })
  if (mfa.data) {
    const own = mfa.data.authenticator || mfa.data.passkeys > 0
    return (
      <div className="space-y-4">
        {own && <SecondStepForm path="/auth/mfa/step-up" steps={{ authenticator: mfa.data.authenticator, passkey: mfa.data.passkeys > 0 }} onDone={onDone} />}
        {mfa.data.microsoft && <ConfirmWithMicrosoft primary={!own} onDone={onDone} />}
      </div>
    )
  }
  if (mfa.error) return <ErrorState error={mfa.error} what="your second steps" onRetry={() => void mfa.refetch()} />
  return <Loading />
}
