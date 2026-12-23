import type { ReactNode } from 'react'
import { ApiError } from '../api/client'
import { Button, cx } from '../ui'

export interface ErrorStateProps {
  error: unknown
  /** What was being loaded, as in "the host list". */
  what: string
  onRetry?: () => void
  /** Another way out, such as a link back to the list. */
  children?: ReactNode
  full?: boolean
}

/** Says why something could not be shown. "Not found" and "not allowed" are
 * final; anything else offers to try again (#53, #54). */
export function ErrorState({ error, what, onRetry, children, full }: ErrorStateProps) {
  const e = error instanceof ApiError ? error : null
  const final = e?.status === 404 || e?.status === 403
  const title = e?.status === 404 ? 'Not found' : e?.status === 403 ? 'You do not have access to this' : `Could not load ${what}`
  return (
    <div role="alert" className={cx('flex flex-col items-center justify-center gap-3 px-6 text-center', full ? 'h-full' : 'py-16')}>
      <h2 className="text-lg font-semibold">{title}</h2>
      <p className="max-w-md text-sm text-muted">{e?.message ?? 'Something went wrong in this page.'}</p>
      {(!final && onRetry) || children ? (
        <div className="flex items-center gap-3">
          {!final && onRetry && (
            <Button variant="primary" onClick={onRetry}>
              Try again
            </Button>
          )}
          {children}
        </div>
      ) : null}
      {!final && e?.requestId && <p className="font-mono text-xs text-muted">Request {e.requestId}</p>}
    </div>
  )
}
