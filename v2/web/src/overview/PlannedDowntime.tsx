import { useState } from 'react'
import { Link } from 'react-router'
import { appliesTo } from '../downtime/downtime'
import { DowntimeDialog } from '../downtime/DowntimeDialog'
import type { Ahead } from '../downtime/series'
import { SeriesDialog } from '../downtime/SeriesDialog'
import { When } from '../downtime/When'
import { Time } from '../time/Time'
import { Card, ScrollBox } from '../ui'
import { Chip } from '../ui/Chip'
import { useAhead } from './active'

/** The downtime that goes on, and what comes next. */
export function PlannedDowntime({ site }: { site: string }) {
  const [shown, setShown] = useState<Ahead['of'] | null>(null)
  const query = useAhead(site)
  const rows = query.data
  return (
    <Card
      title="Planned downtime"
      className="grow"
      actions={
        <Link to="/downtimes" className="text-brand hover:underline">
          All downtimes
        </Link>
      }
    >
      {query.isError && !rows ? (
        <p className="text-sm text-muted">Could not load it: {query.error.message}</p>
      ) : !rows ? (
        <div className="h-32 animate-pulse rounded bg-raised" />
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted">None.</p>
      ) : (
        <ScrollBox label="Planned downtime">
          <ul className="border-t border-line/60 text-sm">
            {rows.map((a) => (
              <li key={a.key} className="flex items-start gap-3 border-b border-line/60 py-2.5 pr-1 last:border-0">
                <div className="min-w-0 flex-1">
                  <p className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    {a.now && <Chip kind="brand">Now</Chip>}
                    <button type="button" onClick={() => setShown(a.of)} className="min-w-0 break-words text-left font-semibold text-brand hover:underline">
                      {a.of.reason}
                    </button>
                  </p>
                  <p className="mt-1 line-clamp-1 break-words text-muted">{appliesTo(a.of)}</p>
                </div>
                <span className="shrink-0 text-right text-muted">
                  {a.now ? (
                    <>
                      until <Time at={a.ends_at} style="day" />
                    </>
                  ) : (
                    <When of={a} />
                  )}
                </span>
              </li>
            ))}
          </ul>
        </ScrollBox>
      )}
      {shown && ('repeats' in shown ? <SeriesDialog id={shown.id} onClose={() => setShown(null)} /> : <DowntimeDialog of={shown} onClose={() => setShown(null)} />)}
    </Card>
  )
}
