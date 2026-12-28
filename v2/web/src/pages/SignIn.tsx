import { useState, type FormEvent } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link, useLocation, useSearchParams } from 'react-router'
import { ApiError, api } from '../api/client'
import type { SecondSteps } from '../api/types'
import { AuthLayout } from '../auth/AuthLayout'
import { tellEye } from '../auth/eye-moods'
import { goToMicrosoft, type SignInAnswer } from '../auth/microsoft'
import { RecoveryCodes } from '../auth/RecoveryCodes'
import { SecondStepForm } from '../auth/SecondStepForm'
import { SecondStepSetup } from '../auth/SecondStepSetup'
import { useSignInOptions } from '../auth/use-sign-in-options'
import { useSignedIn } from '../auth/use-signed-in'
import { checkPasskey, passkeysSupported } from '../auth/webauthn'
import { FormError } from '../feedback/FormError'
import { Button, PasswordInput, TextInput } from '../ui'

type Stage = { at: 'password' } | { at: 'second'; steps: SecondSteps } | { at: 'setup' } | { at: 'codes'; codes: string[] }

const after = (r: SignInAnswer): Stage => (r.next === 'mfa' ? { at: 'second', steps: r.second_steps } : { at: 'setup' })

/** Signing in: password, then the second step if the account needs one; or a passkey alone. */
export function SignIn() {
  // Someone who comes back from Microsoft without a second step starts there.
  const from = useLocation().state as SignInAnswer | null
  const [stage, setStage] = useState<Stage>(() => (from?.next ? after(from) : { at: 'password' }))
  const [params] = useSearchParams()
  const [notice, setNotice] = useState<string | null>(null)
  const signedIn = useSignedIn()
  const done = () => signedIn(params.get('next'))
  const restart = (why?: string) => {
    setNotice(why ?? null)
    setStage({ at: 'password' })
  }

  switch (stage.at) {
    case 'password':
      return <Password notice={notice} next={params.get('next')} onNext={(r) => (r.next === 'done' ? void done() : setStage(after(r)))} onDone={() => void done()} />
    case 'second':
      return <SecondStep steps={stage.steps} onDone={() => void done()} onRestart={restart} />
    case 'setup':
      return (
        <AuthLayout title="Set up your second step">
          <SecondStepSetup onDone={(codes) => (codes.length > 0 ? setStage({ at: 'codes', codes }) : void done())} />
        </AuthLayout>
      )
    case 'codes':
      return (
        <AuthLayout title="Recovery codes" heading={null}>
          <RecoveryCodes codes={stage.codes} onDone={() => void done()} />
        </AuthLayout>
      )
  }
}

function Password({ notice, next, onNext, onDone }: { notice: string | null; next: string | null; onNext: (answer: SignInAnswer) => void; onDone: () => void }) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const signIn = useMutation({
    mutationFn: () => api<SignInAnswer>('POST', '/auth/sign-in', { username: username.trim(), password }),
    onSuccess: onNext,
    onError: (e) => {
      setPassword('')
      tellEye(e)
    },
  })
  const passkey = useMutation({ mutationFn: () => checkPasskey('/auth/passkey/sign-in'), onSuccess: onDone })

  const options = useSignInOptions()
  const microsoft = useMutation({ mutationFn: () => goToMicrosoft('sign-in', next) })

  const submit = (e: FormEvent) => {
    e.preventDefault()
    passkey.reset()
    microsoft.reset()
    signIn.mutate()
  }
  return (
    <AuthLayout title="Sign in" heading={null}>
      <form onSubmit={submit} className="space-y-4">
        {notice && !signIn.error && (
          <p role="alert" className="rounded-md border border-warn/40 bg-warn/10 px-3 py-2 text-sm">
            {notice}
          </p>
        )}
        <TextInput
          label="Username"
          name="username"
          autoComplete="username"
          autoCapitalize="none"
          spellCheck={false}
          autoFocus
          value={username}
          onChange={(e) => setUsername(e.target.value)}
        />
        <PasswordInput label="Password" name="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
        <FormError error={signIn.error ?? passkey.error ?? microsoft.error} />
        <Button type="submit" variant="primary" className="w-full" busy={signIn.isPending}>
          Sign in
        </Button>
        {passkeysSupported() && (
          <Button className="w-full" busy={passkey.isPending} onClick={() => passkey.mutate()}>
            Sign in with a passkey
          </Button>
        )}
        {options?.microsoft && (
          <>
            <div className="flex items-center gap-3 text-sm text-muted">
              <span className="h-px flex-1 bg-line" />
              or
              <span className="h-px flex-1 bg-line" />
            </div>
            <Button className="w-full" busy={microsoft.isPending} onClick={() => microsoft.mutate()}>
              <img src="/microsoft.svg" alt="" className="h-4 w-4" />
              Sign in with Microsoft
            </Button>
          </>
        )}
        <p className="text-center text-sm">
          <Link to="/forgot-password" className="text-brand hover:underline">
            Forgot your password?
          </Link>
        </p>
      </form>
    </AuthLayout>
  )
}

function SecondStep({ steps, onDone, onRestart }: { steps: SecondSteps; onDone: () => void; onRestart: (why?: string) => void }) {
  return (
    <AuthLayout
      title="Second step"
      footer={
        <button type="button" onClick={() => onRestart()} className="text-brand hover:underline">
          Start over
        </button>
      }
    >
      <SecondStepForm
        path="/auth/mfa/verify"
        steps={steps}
        onDone={onDone}
        onError={(e) => {
          tellEye(e)
          // The wait for the second step ends after 10 minutes, or after too
          // many wrong codes: then it starts over with the password.
          if (e instanceof ApiError && e.status === 401 && e.code === 'unauthorized') onRestart('That took too long. Sign in again.')
        }}
      />
    </AuthLayout>
  )
}
