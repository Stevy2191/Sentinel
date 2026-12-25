import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { fullTitle, type ProblemPage } from '../problems/problems'
import { Lasted } from '../time/Lasted'
import { Time } from '../time/Time'
import { Card, ScrollBox, cx } from '../ui'
import { Chip } from '../ui/Chip'

/** The problems that ended last, and what fixed them. Symptoms ended with
 * their cause, and planned work is no fix. */
export function RecentlyFixed({ site }: { site: string }) {
  const at = site && `&folder_id=${site}`
  const path = `/problems?state=closed&symptoms=false&in_downtime=false&sort=closed&dir=desc&limit=50${at}`
  const query = useQuery({ queryKey: ['problems', 'fixed', path], queryFn: ({ signal }) => api<ProblemPage>('GET', path, undefined, signal), meta: LIVE })
  const rows = query.data?.items
  return (
    <Card
      title="Recently fixed"
      className="flex flex-col"
      actions={
        <Link to={`/problems?state=closed${at}`} className="text-brand hover:underline">
          History
        </Link>
      }
    >
      {query.isError && !rows ? (
        <p className="text-sm text-muted">Could not load them: {query.error.message}</p>
      ) : !rows ? (
        <div className="h-32 animate-pulse rounded bg-raised" />
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted">None.</p>
      ) : (
        <ScrollBox label="Recently fixed" fill>
          <ul className="border-t border-line/60 text-sm">
            {rows.map((p) => {
              // Written by people and devices: always plain text.
              const how = p.fix ?? p.close_note
              return (
                <li key={p.id} className="flex items-start gap-3 border-b border-line/60 py-2.5 pr-1 last:border-0">
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-x-2 gap-y-1">
                      <Link to={`/problems/${p.id}`} className="min-w-0 break-words font-semibold text-brand hover:underline">
                        {fullTitle(p, p.host.name)}
                      </Link>
                      {p.needs_fix && <Chip kind="warn">Needs a fix note</Chip>}
                    </p>
                    {how && <p className={cx('mt-1 line-clamp-1 break-words', !p.fix && 'text-muted')}>{how}</p>}
                  </div>
                  <span className="shrink-0 text-right text-muted">
                    {p.closed_at && <Time at={p.closed_at} style="relative" />}
                    <span className="mt-1 block">
                      lasted <Lasted from={p.opened_at} to={p.closed_at} />
                    </span>
                  </span>
                </li>
              )
            })}
          </ul>
        </ScrollBox>
      )}
    </Card>
  )
}
