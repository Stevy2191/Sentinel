import { useCallback, useState, type ReactNode } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { ApiError, api } from '../api/client'
import { fieldError } from '../api/field-error'
import type { MfaStatus } from '../api/types'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button, Modal, PasswordInput } from '../ui'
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
        description="This is a sensitive change, so Sentinel asks you to confirm it."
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

/** Asks for a second step this account has, or for its password if it needs none. */
function ConfirmForm({ onDone }: { onDone: () => void }) {
  const mfa = useQuery({ queryKey: ['step-up', 'mfa'], queryFn: ({ signal }) => api<MfaStatus>('GET', '/auth/mfa', undefined, signal), gcTime: 0 })
  if (mfa.data?.password) return <ConfirmPassword onDone={onDone} />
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

function ConfirmPassword({ onDone }: { onDone: () => void }) {
  const [password, setPassword] = useState('')
  const confirm = useMutation({ mutationFn: () => api('POST', '/auth/mfa/step-up', { password }), onSuccess: onDone, onError: () => setPassword('') })
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        confirm.mutate()
      }}
      className="space-y-4"
    >
      <PasswordInput label="Your password" autoComplete="current-password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)} error={fieldError(confirm.error, 'password')} />
      <FormError error={confirm.error} shown={['password']} />
      <Button type="submit" variant="primary" className="w-full" busy={confirm.isPending} disabled={!password}>
        Continue
      </Button>
    </form>
  )
}
