import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link } from 'react-router'
import { ApiError, api } from '../api/client'
import { AuthLayout } from '../auth/AuthLayout'
import { FormError } from '../feedback/FormError'
import { Button, TextInput } from '../ui'

const BACK = (
  <Link to="/login" className="text-brand hover:underline">
    Back to sign-in
  </Link>
)

/** Asks for a reset link by email. The answer never says whether the
 * account exists. */
export function ForgotPassword() {
  const [login, setLogin] = useState('')
  const send = useMutation({ mutationFn: () => api('POST', '/auth/password-reset', { login: login.trim() }) })
  // Email is not set up. The server's reason tells an administrator what to do.
  const noEmail = send.error instanceof ApiError && send.error.code === 'conflict'

  if (send.isSuccess) {
    return (
      <AuthLayout title="Check your email" footer={BACK}>
        <p className="text-sm text-muted">
          If <strong className="break-all text-fg">{login.trim()}</strong> is a local account with an email address, a link to choose a new password is on its way. It works once, for an hour.
        </p>
        <p className="mt-3 text-sm text-muted">Nothing after a few minutes? Check your spam folder, or ask an administrator to reset it.</p>
      </AuthLayout>
    )
  }
  return (
    <AuthLayout title="Forgot your password?" footer={BACK}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          send.mutate()
        }}
        className="space-y-4"
      >
        <TextInput
          label="Username or email"
          autoFocus
          autoCapitalize="none"
          spellCheck={false}
          autoComplete="username"
          value={login}
          onChange={(e) => setLogin(e.target.value)}
          help="Accounts from Active Directory change their password there, not here."
        />
        <FormError error={noEmail ? new Error('This Sentinel cannot send email yet. Ask an administrator to help you sign in.') : send.error} />
        <Button type="submit" variant="primary" className="w-full" busy={send.isPending} disabled={!login.trim()}>
          Email me a link
        </Button>
      </form>
    </AuthLayout>
  )
}
