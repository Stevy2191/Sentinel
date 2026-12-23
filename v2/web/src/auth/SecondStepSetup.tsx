import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../api/client'
import { FormError } from '../feedback/FormError'
import { Button, cx } from '../ui'
import { AuthenticatorSetup } from './AuthenticatorSetup'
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
  return (
    <AuthenticatorSetup
      start={() => api('POST', '/auth/mfa/authenticator')}
      confirm={async (code) => onDone((await api<{ recovery_codes: string[] }>('POST', '/auth/mfa/authenticator/confirm', { code })).recovery_codes)}
    />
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
