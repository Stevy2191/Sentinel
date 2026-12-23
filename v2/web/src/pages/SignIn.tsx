import { useState, type FormEvent } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useSearchParams } from 'react-router'
import { ApiError, api } from '../api/client'
import { fieldError } from '../api/field-error'
import { ME_KEY } from '../api/query-client'
import type { SetupStatus } from '../api/types'
import { AuthLayout } from '../auth/AuthLayout'
import { CodeInput } from '../auth/CodeInput'
import { RecoveryCodes } from '../auth/RecoveryCodes'
import { SecondStepSetup } from '../auth/SecondStepSetup'
import { safeNext } from '../auth/session'
import { checkPasskey, passkeysSupported } from '../auth/webauthn'
import { FormError } from '../feedback/FormError'
import { Button, PasswordInput, TextInput } from '../ui'

type Stage = { at: 'password' } | { at: 'second' } | { at: 'setup' } | { at: 'codes'; codes: string[] }

/** Signing in: password, then the second step; or a passkey alone. */
export function SignIn() {
  const [stage, setStage] = useState<Stage>({ at: 'password' })
  const [params] = useSearchParams()
  const [notice, setNotice] = useState<string | null>(null)
  const client = useQueryClient()
  const navigate = useNavigate()

  const done = async () => {
    await client.resetQueries({ queryKey: ME_KEY })
    // The first admin who left halfway goes back to the rest of setup.
    const setup = await api<SetupStatus>('GET', '/setup').catch(() => null)
    await navigate(setup?.step === 'continue' ? '/setup' : safeNext(params.get('next')), { replace: true })
  }
  const restart = (why?: string) => {
    setNotice(why ?? null)
    setStage({ at: 'password' })
  }

  switch (stage.at) {
    case 'password':
      return <Password notice={notice} onNext={(next) => setStage({ at: next === 'mfa' ? 'second' : 'setup' })} onDone={() => void done()} />
    case 'second':
      return <SecondStep onDone={() => void done()} onRestart={restart} />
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

function Password({ notice, onNext, onDone }: { notice: string | null; onNext: (next: 'mfa' | 'mfa_setup') => void; onDone: () => void }) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const signIn = useMutation({
    mutationFn: () => api<{ next: 'mfa' | 'mfa_setup' }>('POST', '/auth/sign-in', { username: username.trim(), password }),
    onSuccess: (r) => onNext(r.next),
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
          autoComplete="username"
          autoCapitalize="none"
          spellCheck={false}
          autoFocus
          value={username}
          onChange={(e) => setUsername(e.target.value)}
        />
        <PasswordInput label="Password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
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

function SecondStep({ onDone, onRestart }: { onDone: () => void; onRestart: (why?: string) => void }) {
  const [recovery, setRecovery] = useState(false)
  const [code, setCode] = useState('')
  // The wait for the second step ends after 10 minutes, or after too many
  // wrong codes: then it starts over with the password.
  const failed = (e: Error) => {
    if (e instanceof ApiError && e.status === 401 && e.code === 'unauthorized') onRestart('That took too long. Sign in again.')
    setCode('')
  }
  const verify = useMutation({
    mutationFn: (value: string) => api('POST', '/auth/mfa/verify', recovery ? { recovery_code: value } : { code: value }),
    onSuccess: onDone,
    onError: failed,
  })
  const passkey = useMutation({ mutationFn: () => checkPasskey('/auth/mfa/passkey'), onSuccess: onDone, onError: failed })
  const error = fieldError(verify.error, 'code')

  return (
    <AuthLayout
      title="Second step"
      footer={
        <button type="button" onClick={() => onRestart()} className="text-brand hover:underline">
          Start over
        </button>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault()
          passkey.reset()
          verify.mutate(code)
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
        {passkeysSupported() && (
          <Button className="w-full" busy={passkey.isPending} onClick={() => passkey.mutate()}>
            Use a passkey
          </Button>
        )}
        <p className="text-center text-sm">
          <button
            type="button"
            onClick={() => {
              setRecovery((r) => !r)
              setCode('')
              verify.reset()
            }}
            className="text-brand hover:underline"
          >
            {recovery ? 'Use the authenticator app' : 'Use a recovery code'}
          </button>
        </p>
      </form>
    </AuthLayout>
  )
}
