import { Link } from 'react-router'
import { agentStopped, movedTitle, problemTitle } from '../problems/problems'
import { Lasted } from '../time/Lasted'
import { Time } from '../time/Time'
import { latestEvents, type PastProblem } from './host'

const MOST = 6
const BAD = new Set(['high', 'disaster'])

/** What went wrong on a host last, and what came right again. */
export function LatestEvents({ problems }: { problems: PastProblem[] | undefined }) {
  if (!problems) return <div className="h-24 animate-pulse rounded bg-raised" />
  const events = latestEvents(problems, MOST)
  if (events.length === 0) return <p className="text-sm text-muted">No problems so far.</p>
  return (
    <table className="stack flush w-full text-sm" aria-label="Latest events">
      <thead className="text-left text-xs text-muted">
        <tr className="border-b border-line">
          <th className="w-44 py-2 pr-3 font-medium">When</th>
          <th className="py-2 pr-3 font-medium">What happened</th>
          <th className="w-44 py-2 font-medium">For</th>
        </tr>
      </thead>
      <tbody>
        {events.map(({ at, ended, problem: p }) => (
          <tr key={`${p.id}${ended ? ' ended' : ''}`} className="border-b border-line/60 last:border-0">
            <td className="py-2 pr-3 align-top text-muted">
              <Time at={at} />
            </td>
            <td className="py-2 pr-3 align-top max-md:order-first max-md:basis-full">
              <span aria-hidden className={ended ? 'text-ok' : BAD.has(p.severity) ? 'text-crit' : 'text-warn'}>
                {ended ? '✓ ' : BAD.has(p.severity) ? '✕ ' : '▲ '}
              </span>
              <Link to={`/problems/${p.id}`} className="font-medium hover:underline">
                {ended ? over(p) : problemTitle(p)}
              </Link>
              {!ended && <span className="line-clamp-1 break-words text-muted">{p.output}</span>}
            </td>
            <td className="py-2 align-top text-muted">
              {ended && 'after '}
              <Lasted from={p.opened_at} to={p.closed_at} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

const over = (p: PastProblem) => (movedTitle(p) ? 'The servers that moved are back' : p.service || p.trigger ? `${problemTitle(p)} is fine again` : agentStopped(p) ? 'The agent reports again' : 'Host is up again')
