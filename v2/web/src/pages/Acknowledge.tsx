import { useMutation, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { AuthLayout } from '../auth/AuthLayout'
import { BadLink } from '../auth/BadLink'
import { useLinkToken } from '../auth/link-token'
import { FormError } from '../feedback/FormError'
import { Loading } from '../feedback/Loading'
import { SeverityBadge } from '../status/SeverityBadge'
import { Button } from '../ui'

interface Ack {
  person: string
  open: number
  total: number
  problems: Array<{ id: number; name: string; severity: string; state: 'open' | 'acknowledged' | 'closed'; acked_by: string | null }>
}

const stateOf = (p: Ack['problems'][number]) => (p.state === 'closed' ? 'Over' : p.acked_by ? `${p.acked_by} is on it` : null)

/** Where the "Acknowledge" link in an alert leads. It works without signing
 * in, and only when someone presses the button: mail programs open links by
 * themselves to check them. */
export function Acknowledge() {
  const token = useLinkToken()
  const link = useQuery({
    queryKey: ['acknowledge-link', token],
    queryFn: () => api<Ack>('POST', '/acknowledge/check', { token }),
    staleTime: Infinity,
  })
  const save = useMutation({ mutationFn: () => api<Ack>('POST', '/acknowledge', { token }) })

  const error = link.error
  if (error) {
    return (
      <BadLink error={error} onRetry={() => void link.refetch()}>
        <Link to="/problems" className="text-brand hover:underline">
          Open the problems
        </Link>
      </BadLink>
    )
  }
  const v = save.data ?? link.data
  if (!v) return <Loading full />
  const one = v.total === 1 ? v.problems[0] : undefined
  const title = save.data ? 'Acknowledged' : v.open === 0 ? 'Nothing left to acknowledge' : v.open === 1 ? 'Acknowledge this problem?' : `Acknowledge ${v.open} problems?`
  return (
    <AuthLayout
      title={title}
      footer={
        <Link to={one ? `/problems/${one.id}` : '/problems'} className="text-brand hover:underline">
          {one ? 'Open the problem' : 'Open the problems'}
        </Link>
      }
    >
      <ul className="max-h-72 space-y-3 overflow-y-auto">
        {v.problems.map((p) => (
          <li key={p.id} className="flex items-start gap-3 text-sm">
            <SeverityBadge severity={p.severity} />
            <span className="min-w-0 break-words">
              {p.name}
              {stateOf(p) && <span className="block text-muted">{stateOf(p)}</span>}
            </span>
          </li>
        ))}
        {v.total > v.problems.length && <li className="text-sm text-muted">and {v.total - v.problems.length} more</li>}
      </ul>
      {!save.data && v.open > 0 && (
        <div className="mt-6 space-y-3">
          <FormError error={save.error} />
          <Button variant="primary" className="w-full" busy={save.isPending} onClick={() => save.mutate()}>
            Acknowledge as {v.person}
          </Button>
        </div>
      )}
    </AuthLayout>
  )
}
