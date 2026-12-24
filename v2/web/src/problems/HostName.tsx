import { Link } from 'react-router'
import type { Problem } from './problems'

/** A problem's host: a link, or only the old name when it was deleted. */
export function HostName({ of: p, className = '' }: { of: Pick<Problem, 'host' | 'host_deleted'>; className?: string }) {
  if (p.host_deleted) {
    return (
      <span className={className}>
        {p.host.name} <span className="font-normal text-muted">(deleted)</span>
      </span>
    )
  }
  return (
    <Link to={`/hosts/${p.host.id}`} className={`${className} text-brand hover:underline`}>
      {p.host.name}
    </Link>
  )
}
