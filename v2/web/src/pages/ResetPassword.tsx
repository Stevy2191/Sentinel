import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { AuthLayout } from '../auth/AuthLayout'
import { BadLink } from '../auth/BadLink'
import { useLinkToken } from '../auth/link-token'
import { NewPassword } from '../auth/NewPassword'
import { longEnough } from '../auth/password'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button } from '../ui'

/** Where the link in a password reset email leads. */
export function ResetPassword() {
  const token = useLinkToken()
  const [password, setPassword] = useState('')
  const link = useQuery({
    queryKey: ['reset-link', token],
    queryFn: () => api<{ username: string }>('POST', '/auth/password-reset/check', { token }),
    staleTime: Infinity,
  })
  const save = useMutation({ mutationFn: () => api('POST', '/auth/password-reset/finish', { token, new_password: password }) })

  if (link.error) {
    return (
      <BadLink error={link.error} onRetry={() => void link.refetch()}>
        <Link to="/forgot-password" className="text-brand hover:underline">
          Get a new link
        </Link>
      </BadLink>
    )
  }
  if (!link.data) return <Loading full />
  if (save.isSuccess) {
    return (
      <AuthLayout title="Password changed">
        <p className="mb-4 text-sm text-muted">You are signed out everywhere. Sign in with the new password and your second step.</p>
        <Link to="/login" className="flex h-10 items-center justify-center rounded-md bg-primary text-sm font-medium text-on-primary hover:bg-primary/90">
          Sign in
        </Link>
      </AuthLayout>
    )
  }
  return (
    <AuthLayout title="Choose a new password">
      <form
        onSubmit={(e) => {
          e.preventDefault()
          save.mutate()
        }}
        className="space-y-4"
      >
        <p className="text-sm text-muted">
          For the account <strong className="text-fg">{link.data.username}</strong>.
        </p>
        <input type="text" name="username" autoComplete="username" value={link.data.username} readOnly hidden />
        <NewPassword label="New password" autoFocus value={password} onChange={setPassword} error={fieldError(save.error, 'new_password')} />
        <FormError error={save.error} shown={['new_password']} />
        <Button type="submit" variant="primary" className="w-full" busy={save.isPending} disabled={!longEnough(password)}>
          Save the password
        </Button>
      </form>
    </AuthLayout>
  )
}
