import { useQueryClient } from '@tanstack/react-query'
import { Navigate, useNavigate } from 'react-router'
import { ME_KEY } from '../api/query-client'
import { AuthLayout } from '../auth/AuthLayout'
import { ChangePassword } from '../auth/ChangePassword'
import { useMe, useSignOut } from '../auth/session'

/** After an admin reset: a new password before anything else. */
export function RequiredPassword() {
  const { user } = useMe()
  const client = useQueryClient()
  const navigate = useNavigate()
  const signOut = useSignOut()
  if (!user.must_change_password) return <Navigate to="/" replace />
  return (
    <AuthLayout
      title="Choose a new password"
      footer={
        <button type="button" onClick={() => signOut.mutate()} className="text-brand hover:underline">
          Sign out
        </button>
      }
    >
      <p className="mb-4 text-sm text-muted">An administrator reset your password. Choose your own to continue.</p>
      <ChangePassword
        username={user.username}
        onDone={() => {
          void client.resetQueries({ queryKey: ME_KEY }).then(() => navigate('/', { replace: true }))
        }}
      />
    </AuthLayout>
  )
}
