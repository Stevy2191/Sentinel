import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import type { Severity } from '../host/host'
import { LIVE } from '../live/live'
import { SeverityBadge } from '../status/SeverityBadge'
import { StateBadge } from '../status/StateBadge'
import { Card, ScrollBox } from '../ui'
import { fullTitle } from './problems'

interface Caused {
  problems: Array<{ id: number; host: { id: number; name: string }; service: string; trigger: string; severity: Severity }>
  hosts: Array<{ id: number; name: string }>
}

/** What a problem causes: nobody is told about these. */
export function Symptoms({ problem }: { problem: number }) {
  const caused = useQuery({ queryKey: ['problems', 'symptoms', problem], queryFn: ({ signal }) => api<Caused>('GET', `/problems/${problem}/symptoms`, undefined, signal), meta: LIVE })
  return (
    <Card title="Symptoms" detail="nobody is told about these">
      {caused.isError && !caused.data ? (
        <p className="text-sm text-muted">Could not load them: {caused.error.message}</p>
      ) : !caused.data ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : (
        <ScrollBox label="Symptoms">
          <ul className="divide-y divide-line/60 text-sm">
            {caused.data.hosts.map((h) => (
              <li key={`h${h.id}`} className="flex items-center gap-3 py-2">
                <span className="min-w-20 shrink-0">
                  <StateBadge of="host" state="unreachable" />
                </span>
                <Link to={`/hosts/${h.id}`} className="min-w-0 break-words text-brand hover:underline">
                  {h.name}
                </Link>
              </li>
            ))}
            {caused.data.problems.map((p) => (
              <li key={p.id} className="flex items-center gap-3 py-2">
                <span className="min-w-20 shrink-0">
                  <SeverityBadge severity={p.severity} />
                </span>
                <Link to={`/problems/${p.id}`} className="min-w-0 break-words text-brand hover:underline">
                  {fullTitle(p, p.host.name)}
                </Link>
              </li>
            ))}
          </ul>
        </ScrollBox>
      )}
    </Card>
  )
}
