import { useState, type FormEvent } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { ApiError, api } from '../api/client'
import { ME_KEY } from '../api/query-client'
import type { Me, SecondSteps, SetupStatus } from '../api/types'
import { AuthLayout } from '../auth/AuthLayout'
import { RecoveryCodes } from '../auth/RecoveryCodes'
import { SecondStepForm } from '../auth/SecondStepForm'
import { SecondStepSetup } from '../auth/SecondStepSetup'
import { safeNext } from '../auth/session'
import { checkPasskey, passkeysSupported } from '../auth/webauthn'
import { FormError } from '../feedback/FormError'
import { Button, PasswordInput, TextInput } from '../ui'

type SignInAnswer = { next: 'mfa' | 'mfa_setup'; second_steps: SecondSteps }
type Stage = { at: 'password' } | { at: 'second'; steps: SecondSteps } | { at: 'setup' } | { at: 'codes'; codes: string[] }

/** Signing in: password, then the second step; or a passkey alone. */
export function SignIn() {
  const [stage, setStage] = useState<Stage>({ at: 'password' })
  const [params] = useSearchParams()
  const [notice, setNotice] = useState<string | null>(null)
  const client = useQueryClient()
  const navigate = useNavigate()

  const done = async () => {
    await client.resetQueries({ queryKey: ME_KEY })
    await navigate(await landing(), { replace: true })
  }
  const landing = async () => {
    // The first admin who left halfway goes back to the rest of setup.
    const setup = await api<SetupStatus>('GET', '/setup').catch(() => null)
    if (setup?.step === 'continue') return '/setup'
    if (params.has('next')) return safeNext(params.get('next'))
    const me = await client.fetchQuery({ queryKey: ME_KEY, queryFn: () => api<Me>('GET', '/auth/me') }).catch(() => null)
    return safeNext(me?.preferences.start_page ?? null)
  }
  const restart = (why?: string) => {
    setNotice(why ?? null)
    setStage({ at: 'password' })
  }

  switch (stage.at) {
    case 'password':
      return <Password notice={notice} onNext={(r) => setStage(r.next === 'mfa' ? { at: 'second', steps: r.second_steps } : { at: 'setup' })} onDone={() => void done()} />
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

function Password({ notice, onNext, onDone }: { notice: string | null; onNext: (answer: SignInAnswer) => void; onDone: () => void }) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const signIn = useMutation({
    mutationFn: () => api<SignInAnswer>('POST', '/auth/sign-in', { username: username.trim(), password }),
    onSuccess: onNext,
    onError: () => setPassword(''),
  })
  const passkey = useMutation({ mutationFn: () => checkPasskey('/auth/passkey/sign-in'), onSuccess: onDone })

  const submit = (e: FormEvent) => {
    e.preventDefault()
    passkey.reset()
    signIn.mutate()
  }
  return (
    <AuthLayout title="Sign in" heading={null} footer="With a password, you’ll be asked for your second step next.">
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
        <FormError error={signIn.error ?? passkey.error} />
        <Button type="submit" variant="primary" className="w-full" busy={signIn.isPending}>
          Sign in
        </Button>
        {passkeysSupported() && (
          <Button className="w-full" busy={passkey.isPending} onClick={() => passkey.mutate()}>
            Sign in with a passkey
          </Button>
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
          // The wait for the second step ends after 10 minutes, or after too
          // many wrong codes: then it starts over with the password.
          if (e instanceof ApiError && e.status === 401 && e.code === 'unauthorized') onRestart('That took too long. Sign in again.')
        }}
      />
    </AuthLayout>
  )
}
