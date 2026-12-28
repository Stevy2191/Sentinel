import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { SeverityBadge } from '../status/SeverityBadge'
import { Time } from '../time/Time'
import { Card, ScrollBox, STICKY_HEAD } from '../ui'
import { problemTitle, type Problem, type ProblemPage } from './problems'

/** What else is or was wrong on the host in the last week: often the cause.
 * What this one causes has its own card. */
export function OtherProblems({ problem }: { problem: Problem }) {
  const path = `/problems?host_id=${problem.host.id}&state=all&hours=168&limit=51`
  const others = useQuery({ queryKey: ['problems', 'others', path], queryFn: ({ signal }) => api<ProblemPage>('GET', path, undefined, signal), meta: LIVE })
  const rows = others.data?.items.filter((p) => p.id !== problem.id && p.root?.id !== problem.id).slice(0, 50)
  return (
    <Card
      title={`Other problems on ${problem.host.name}`}
      detail="last 7 days"
      actions={
        <Link to={`/problems?state=closed&host_id=${problem.host.id}`} className="text-brand hover:underline">
          History
        </Link>
      }
    >
      {others.isError && !rows ? (
        <p className="text-sm text-muted">Could not load them: {others.error.message}</p>
      ) : !rows ? (
        <div className="h-24 animate-pulse rounded bg-raised" />
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted">None.</p>
      ) : (
        <ScrollBox label="Other problems">
          <table className="w-full text-sm" aria-label="Other problems">
            <thead className={STICKY_HEAD}>
              <tr>
                <th className="py-2 pr-3 font-medium">Severity</th>
                <th className="py-2 pr-3 font-medium">Problem</th>
                <th className="py-2 pr-3 font-medium">Started</th>
                <th className="py-2 font-medium">Ended</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((p) => (
                <tr key={p.id} className="border-b border-line/60 last:border-0">
                  <td className="py-2 pr-3 align-top">
                    <SeverityBadge severity={p.severity} />
                  </td>
                  <td className="break-words py-2 pr-3 align-top">
                    <Link to={`/problems/${p.id}`} className="text-brand hover:underline">
                      {problemTitle(p)}
                    </Link>
                  </td>
                  <td className="py-2 pr-3 align-top">
                    <Time at={p.opened_at} style="day" />
                  </td>
                  <td className="py-2 align-top">{p.closed_at ? <Time at={p.closed_at} style="day" /> : <strong className="font-semibold">Still open</strong>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </ScrollBox>
      )}
    </Card>
  )
}
