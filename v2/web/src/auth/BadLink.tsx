import type { ReactNode } from 'react'
import { ApiError } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { AuthLayout } from './AuthLayout'

/** An emailed link that does not work: used, expired or cut short. */
export function BadLink({ error, onRetry, children }: { error: unknown; onRetry: () => void; children: ReactNode }) {
  if (!(error instanceof ApiError) || error.status !== 422) return <ErrorState error={error} what="this page" onRetry={onRetry} full />
  return (
    <AuthLayout title="This link does not work" footer={children}>
      <p className="text-sm text-muted">{error.fields.token ?? error.message}</p>
    </AuthLayout>
  )
}
