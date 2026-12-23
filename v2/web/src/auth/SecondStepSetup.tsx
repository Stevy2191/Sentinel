import { useState, type FormEvent } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button, cx } from '../ui'
import { CodeInput } from './CodeInput'
import { QrCode } from './QrCode'
import { deviceName, passkeysSupported, registerPasskey } from './webauthn'

type Method = 'app' | 'passkey'

/** Setting up the first second step, for a session that waits for one. */
export function SecondStepSetup({ onDone }: { onDone: (codes: string[]) => void }) {
  const [method, setMethod] = useState<Method>('app')
  return (
    <div className="space-y-5">
      <p className="text-sm text-muted">Besides your password, Sentinel asks for a second step at every sign-in. Pick one; you can add the other later.</p>
      <div role="radiogroup" aria-label="Second step at sign-in" className="grid grid-cols-2 gap-2">
        {(
          [
            ['app', 'Authenticator app'],
            ['passkey', 'Passkey'],
          ] as const
        ).map(([key, label]) => (
          <button
            key={key}
            type="button"
            role="radio"
            aria-checked={method === key}
            onClick={() => setMethod(key)}
            className={cx(
              'h-10 rounded-md border text-sm font-medium',
              method === key ? 'border-primary bg-primary text-on-primary' : 'border-line bg-raised hover:bg-raised/70',
            )}
          >
            {label}
          </button>
        ))}
      </div>
      {method === 'app' ? <AppSetup onDone={onDone} /> : <PasskeySetup onDone={onDone} />}
    </div>
  )
}

function AppSetup({ onDone }: { onDone: (codes: string[]) => void }) {
  const [code, setCode] = useState('')
  // A query, so the secret is asked for once: each request replaces it.
  const setup = useQuery({
    queryKey: ['authenticator-setup'],
    queryFn: () => api<{ secret: string; otpauth_uri: string }>('POST', '/auth/mfa/authenticator'),
    staleTime: Infinity,
    gcTime: 0,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  })
  const confirm = useMutation({
    mutationFn: () => api<{ recovery_codes: string[] }>('POST', '/auth/mfa/authenticator/confirm', { code }),
    onSuccess: (r) => onDone(r.recovery_codes),
  })
  if (setup.error) return <ErrorState error={setup.error} what="the QR code" onRetry={() => void setup.refetch()} />
  if (!setup.data) return <Loading />

  const submit = (e: FormEvent) => {
    e.preventDefault()
    confirm.mutate()
  }
  return (
    <form onSubmit={submit} className="space-y-4">
      <p className="text-sm">Scan this with an authenticator app (Microsoft Authenticator, Google Authenticator, 1Password, Bitwarden and others), then enter the code it shows.</p>
      <div className="flex justify-center">
        <QrCode value={setup.data.otpauth_uri} label="QR code for your authenticator app" />
      </div>
      <details className="text-sm">
        <summary className="cursor-pointer text-brand">Can’t scan it?</summary>
        <p className="mt-2 text-muted">Type this key into the app (time-based, 6 digits):</p>
        <p className="mt-1 break-all rounded bg-bg p-2 font-mono text-xs" data-testid="totp-secret">
          {setup.data.secret.match(/.{1,4}/g)?.join(' ')}
        </p>
      </details>
      <CodeInput value={code} onChange={setCode} autoFocus error={fieldError(confirm.error, 'code')} />
      <FormError error={confirm.error} shown={['code']} />
      <Button type="submit" variant="primary" className="w-full" busy={confirm.isPending} disabled={code.length !== 6}>
        Confirm
      </Button>
    </form>
  )
}

function PasskeySetup({ onDone }: { onDone: (codes: string[]) => void }) {
  const add = useMutation({
    mutationFn: () => registerPasskey(deviceName()),
    onSuccess: (codes) => onDone(codes ?? []),
  })
  if (!passkeysSupported()) {
    return (
      <p className="text-sm text-muted">
        Passkeys need HTTPS and a host name, and this page has neither or your browser does not support them. Use an authenticator app now; you can add a passkey later.
      </p>
    )
  }
  return (
    <div className="space-y-4">
      <p className="text-sm">Use Windows Hello, Touch ID, your phone, a password manager or a security key. Your browser asks which.</p>
      <FormError error={add.error} />
      <Button variant="primary" className="w-full" busy={add.isPending} onClick={() => add.mutate()}>
        Create a passkey
      </Button>
    </div>
  )
}
