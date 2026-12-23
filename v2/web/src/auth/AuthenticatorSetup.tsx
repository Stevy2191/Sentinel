import { useState, type FormEvent } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { fieldError } from '../api/field-error'
import { ErrorState } from '../feedback/ErrorState'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button } from '../ui'
import { CodeInput } from './CodeInput'
import { QrCode } from './QrCode'

export interface AuthenticatorSetupProps {
  /** Asks the server for a new secret. */
  start: () => Promise<{ secret: string; otpauth_uri: string }>
  /** Sends the first code from the app. */
  confirm: (code: string) => Promise<void>
}

/** Scanning a QR code with an authenticator app and proving it worked. */
export function AuthenticatorSetup({ start, confirm }: AuthenticatorSetupProps) {
  const [code, setCode] = useState('')
  // A query, so the secret is asked for once: each request replaces it.
  const setup = useQuery({
    queryKey: ['authenticator-setup'],
    queryFn: start,
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  })
  const save = useMutation({ mutationFn: () => confirm(code), onError: () => setCode('') })
  if (setup.error) return <ErrorState error={setup.error} what="the QR code" onRetry={() => void setup.refetch()} />
  if (!setup.data) return <Loading />

  const submit = (e: FormEvent) => {
    e.preventDefault()
    save.mutate()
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
      <CodeInput value={code} onChange={setCode} autoFocus error={fieldError(save.error, 'code')} />
      <FormError error={save.error} shown={['code']} />
      <Button type="submit" variant="primary" className="w-full" busy={save.isPending} disabled={code.length !== 6}>
        Confirm
      </Button>
    </form>
  )
}
