import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { Link, useNavigate } from 'react-router'
import { api } from '../api/client'
import { fieldError } from '../api/field-error'
import { AuthLayout } from '../auth/AuthLayout'
import { BadLink } from '../auth/BadLink'
import { useLinkToken } from '../auth/link-token'
import { NewPassword } from '../auth/NewPassword'
import { longEnough } from '../auth/password'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { Button, useToast } from '../ui'

/** Where the link in an invitation email leads: choose a password, and the
 * account exists. The second step is set up at the first sign-in. */
export function Invitation() {
  const token = useLinkToken()
  const [password, setPassword] = useState('')
  const navigate = useNavigate()
  const toast = useToast()
  const link = useQuery({
    queryKey: ['invitation', token],
    queryFn: () => api<{ username: string; display_name: string; email: string }>('POST', '/auth/invitation/check', { token }),
    staleTime: Infinity,
  })
  const accept = useMutation({
    mutationFn: () => api('POST', '/auth/invitation/accept', { token, password }),
    onSuccess: () => {
      toast.push({ kind: 'success', title: 'Your account is ready', detail: 'Sign in to set up your second step.' })
      void navigate('/login', { replace: true })
    },
  })

  if (link.error) {
    return (
      <BadLink error={link.error} onRetry={() => void link.refetch()}>
        Ask the person who invited you for a new one, or{' '}
        <Link to="/login" className="text-brand hover:underline">
          sign in
        </Link>{' '}
        if you already have an account.
      </BadLink>
    )
  }
  if (!link.data) return <Loading full />
  const { username, display_name, email } = link.data
  return (
    <AuthLayout title={display_name ? `Welcome, ${display_name}` : 'Welcome to Sentinel'}>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          accept.mutate()
        }}
        className="space-y-4"
      >
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
          <dt className="text-muted">Username</dt>
          <dd className="break-all font-medium">{username}</dd>
          <dt className="text-muted">Email</dt>
          <dd className="break-all">{email}</dd>
        </dl>
        <input type="text" name="username" autoComplete="username" value={username} readOnly hidden />
        <NewPassword label="Choose a password" autoFocus value={password} onChange={setPassword} error={fieldError(accept.error, 'password')} />
        <FormError error={accept.error} shown={['password']} />
        <Button type="submit" variant="primary" className="w-full" busy={accept.isPending} disabled={!longEnough(password)}>
          Create my account
        </Button>
      </form>
    </AuthLayout>
  )
}
