import { useCallback, useState, type ReactNode } from 'react'
import { ApiError } from '../api/client'
import { Modal } from '../ui'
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
        <SecondStepForm
          path="/auth/mfa/step-up"
          onDone={() => {
            waiting?.confirmed()
            setWaiting(null)
          }}
        />
      </Modal>
    </StepUpContext.Provider>
  )
}
