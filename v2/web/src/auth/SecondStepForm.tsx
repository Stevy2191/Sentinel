import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import type { SecondSteps } from '../api/types'
import { fieldError } from '../api/field-error'
import { FormError } from '../feedback/FormError'
import { Button, TextInput } from '../ui'
import { CodeInput } from './CodeInput'
import { checkPasskey, passkeysSupported } from './webauthn'

export interface SecondStepFormProps {
  /** Finishing a sign-in, or confirming it is you while signed in. */
  path: '/auth/mfa/verify' | '/auth/mfa/step-up'
  /** What the account has set up; only these are offered. */
  steps: SecondSteps
  onDone: () => void
  onError?: (error: Error) => void
}

/** Authenticator code or passkey, whichever the account has, or a recovery code. */
export function SecondStepForm({ path, steps, onDone, onError }: SecondStepFormProps) {
  const [recovery, setRecovery] = useState(false)
  const [code, setCode] = useState('')
  const failed = (e: Error) => {
    setCode('')
    onError?.(e)
  }
  const verify = useMutation({
    mutationFn: () => api('POST', path, recovery ? { recovery_code: code } : { code }),
    onSuccess: onDone,
    onError: failed,
  })
  const passkey = useMutation({ mutationFn: () => checkPasskey('/auth/mfa/passkey'), onSuccess: onDone, onError: failed })
  const error = fieldError(verify.error, 'code')

  const usePasskey = steps.passkey && passkeysSupported()
  const passkeyOnly = !steps.authenticator && !recovery
  const passkeyButton = (
    <Button variant={passkeyOnly ? 'primary' : undefined} autoFocus={passkeyOnly} className="w-full" busy={passkey.isPending} onClick={() => passkey.mutate()}>
      Use a passkey
    </Button>
  )
  const toggle = (
    <p className="text-center text-sm">
      <button
        type="button"
        onClick={() => {
          setRecovery((r) => !r)
          setCode('')
          verify.reset()
          passkey.reset()
        }}
        className="text-brand hover:underline"
      >
        {recovery ? 'Use the authenticator app' : 'Use a recovery code'}
      </button>
    </p>
  )

  if (passkeyOnly) {
    return (
      <div className="space-y-4">
        <p className="text-sm text-muted">
          {usePasskey
            ? 'Confirm with the passkey you set up. Your browser asks for it.'
            : 'Your account uses a passkey, and passkeys work only at Sentinel’s own name over HTTPS. Open Sentinel there, or use a recovery code.'}
        </p>
        <FormError error={passkey.error} />
        {usePasskey && passkeyButton}
        {toggle}
      </div>
    )
  }
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        passkey.reset()
        verify.mutate()
      }}
      className="space-y-4"
    >
      {recovery ? (
        <TextInput
          key="recovery"
          label="Recovery code"
          autoFocus
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="xxxx-xxxx-xxxx-xxxx"
          className="font-mono"
          value={code}
          onChange={(e) => setCode(e.target.value)}
          error={error}
          help="One of the codes you saved when you set up your second step. Each works once."
        />
      ) : (
        <CodeInput key="app" autoFocus value={code} onChange={setCode} error={error} />
      )}
      <FormError error={verify.error ?? passkey.error} shown={['code']} />
      <Button type="submit" variant="primary" className="w-full" busy={verify.isPending} disabled={recovery ? !code.trim() : code.length !== 6}>
        Continue
      </Button>
      {usePasskey && passkeyButton}
      {(!recovery || steps.authenticator) && toggle}
    </form>
  )
}
