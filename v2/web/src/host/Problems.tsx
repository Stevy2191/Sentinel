import { useState } from 'react'
import { Link } from 'react-router'
import { agentStopped } from '../problems/problems'
import { SeverityBadge } from '../status/SeverityBadge'
import { Time } from '../time/Time'
import { ScrollBox, STICKY_HEAD } from '../ui'
import { openProblems, type PastProblem } from './host'
import { PastBox } from './PastBox'

const what = (p: PastProblem) => [p.service || (agentStopped(p) ? 'The agent was stopped' : 'Host check'), p.trigger].filter(Boolean).join(': ')

/** What is wrong right now; nothing when nothing is. */
export function OpenProblems({ problems }: { problems: PastProblem[] }) {
  const [all, setAll] = useState(false)
  const { open, caused } = openProblems(problems)
  if (open.length === 0) return null
  return (
    <section aria-label="Open problems" className="rounded-xl border border-crit/50 bg-surface">
      <ScrollBox label="Open problems, a list" low>
      <ul className="divide-y divide-line/60">
        {[...open, ...(all ? caused : [])].map((p) => (
          <li key={p.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-5 py-3 text-sm">
            <SeverityBadge severity={p.severity} />
            <strong className="font-semibold"><Link to={`/problems/${p.id}`} className="hover:underline">{what(p)}</Link></strong>
            <span className="min-w-0 flex-1 basis-64 break-words">{p.output}</span>
            <span className="text-muted">
              Started <Time at={p.opened_at} style="relative" />
            </span>
          </li>
        ))}
      </ul>
      </ScrollBox>
      {caused.length > 0 && (
        <p className="flex flex-wrap items-baseline gap-x-3 border-t border-line/60 px-5 py-3 text-sm text-muted">
          {caused.length === 1 ? '1 other check is not OK because of this.' : `${caused.length} other checks are not OK because of this.`}
          <button type="button" aria-expanded={all} className="text-brand hover:underline" onClick={() => setAll(!all)}>
            {all ? 'Hide' : 'Show'}
          </button>
        </p>
      )}
    </section>
  )
}

/** Problems of the past, and those still open, as a table. */
export function ProblemTable({ host, service }: { host: number; service?: number }) {
  return (
    <PastBox<PastProblem> host={host} what="problems" service={service} name="problems" empty="No problems so far.">
      {(rows) => (
        <table className="stack flush w-full text-sm" aria-label="Problems">
          <thead className={STICKY_HEAD}>
            <tr>
              <th className="py-2 pr-3 font-medium">Started</th>
              <th className="py-2 pr-3 font-medium">Ended</th>
              <th className="py-2 pr-3 font-medium">Severity</th>
              <th className="py-2 pr-3 font-medium">Problem</th>
              <th className="py-2 pr-3 font-medium">Times fired</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((p) => (
              <tr key={p.id} className="border-b border-line/60 last:border-0">
                <td data-h="Started" className="py-2 pr-3 align-top text-muted">
                  <Time at={p.opened_at} />
                </td>
                <td data-h="Ended" className="py-2 pr-3 align-top">{p.closed_at ? <Time at={p.closed_at} /> : <strong className="font-semibold">Still open</strong>}</td>
                <td className="py-2 pr-3 align-top max-md:order-first">
                  <SeverityBadge severity={p.severity} />
                </td>
                <td className="py-2 pr-3 align-top max-md:order-first">
                  <Link to={`/problems/${p.id}`} className="text-brand hover:underline">
                    {what(p)}
                  </Link>
                  <span className="line-clamp-2 break-words text-muted">{p.output}</span>
                  {p.close_note && <span className="block text-xs text-muted">{p.close_note}</span>}
                </td>
                <td data-h="Times fired" className="py-2 pr-3 align-top tabular-nums">{p.times_fired}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </PastBox>
  )
}
