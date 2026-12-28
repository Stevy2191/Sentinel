import { Link } from 'react-router'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { alertLines, useProblemAlerts } from '../problems/alerts'
import { fullTitle, type Problem, type ProblemPage } from '../problems/problems'
import { Time } from '../time/Time'
import { Card } from '../ui'
import { Chip } from '../ui/Chip'

const MOST = 10

/** Serious problems, who took them, and who hears of the rest next. */
export function WhosOnWhat() {
  const problems = useQuery({
    queryKey: ['problems', 'on-call'],
    queryFn: ({ signal }) => api<ProblemPage>('GET', `/problems?severity=high,disaster&suppressed=false&symptoms=false&in_downtime=false&limit=${MOST}`, undefined, signal),
    meta: LIVE,
  })
  const more = (problems.data?.total ?? 0) - MOST
  return (
    <Card
      title="Who’s on what"
      detail="High and up"
      actions={
        more > 0 && (
          <Link to="/problems" className="text-brand hover:underline">
            {more} more
          </Link>
        )
      }
    >
      {problems.isError && !problems.data ? (
        <p className="text-sm text-muted">Could not load the problems: {problems.error.message}</p>
      ) : problems.data?.items.length === 0 ? (
        <p className="text-sm text-muted">Nothing serious is open.</p>
      ) : (
        <table className="w-full text-sm" aria-label="Who’s on what">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pr-3 font-medium">Problem</th>
              <th className="px-3 py-2 font-medium">Claimed by</th>
              <th className="px-3 py-2 font-medium">Started</th>
              <th className="py-2 pl-3 font-medium">Next alert</th>
            </tr>
          </thead>
          <tbody>{problems.data?.items.map((p) => <Row key={p.id} problem={p} />)}</tbody>
        </table>
      )}
    </Card>
  )
}

function Row({ problem: p }: { problem: Problem }) {
  const alerts = useProblemAlerts(p.id).data
  return (
    <tr className="border-b border-line/60 last:border-0">
      <td className="break-words py-2.5 pr-3">
        <Link to={`/problems/${p.id}`} className="text-brand hover:underline">
          {fullTitle(p, p.host.name)}
        </Link>
      </td>
      <td className="px-3 py-2.5">{p.acknowledged ? <span className="font-medium">{p.acknowledged.by}</span> : <Chip kind="warn">Nobody yet</Chip>}</td>
      <td className="px-3 py-2.5">
        <Time at={p.opened_at} style="day" />
      </td>
      <td className="py-2.5 pl-3 text-muted">
        {alerts &&
          alertLines(alerts, p).map((l) => (
            <span key={l.text} className="block">
              {l.text}
              {l.next && (
                <>
                  , <Time at={l.next} style="day" />
                </>
              )}
            </span>
          ))}
      </td>
    </tr>
  )
}
