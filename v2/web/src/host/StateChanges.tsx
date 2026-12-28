import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import { StateBadge } from '../status/StateBadge'
import { HOST_STATES, SERVICE_STATES } from '../status/states'
import { Time } from '../time/Time'
import type { PageOf } from '../status/types'
import { STICKY_HEAD } from '../ui'
import type { StateChange } from './host'
import { PastBox } from './PastBox'

const NONE = 'Nothing has changed state yet.'

/** The stored state as a badge. */
function Badge({ change, state }: { change: StateChange; state: string }) {
  const key = state.toLowerCase()
  if (change.service === '' && key in HOST_STATES) return <StateBadge of="host" state={key as keyof typeof HOST_STATES} soft={change.state_type === 'soft'} />
  if (key in SERVICE_STATES) return <StateBadge of="service" state={key as keyof typeof SERVICE_STATES} soft={change.state_type === 'soft'} />
  return <>{state}</>
}

function Rows({ rows, withCheck }: { rows: StateChange[]; withCheck: boolean }) {
  return (
    <table className="stack flush w-full text-sm" aria-label="State changes">
      <thead className={STICKY_HEAD}>
        <tr>
          <th className="py-2 pr-3 font-medium">When</th>
          <th className="py-2 pr-3 font-medium">State</th>
          {withCheck && <th className="py-2 pr-3 font-medium">Check</th>}
          <th className="py-2 font-medium">Output</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((c) => (
          <tr key={c.id} className="border-b max-md:!flex-row max-md:flex-wrap max-md:gap-x-3 border-line/60 last:border-0">
            <td className="py-2 pr-3 align-top text-muted max-md:order-1 max-md:ml-auto">
              <Time at={c.at} />
            </td>
            <td className="py-2 pr-3 align-top max-md:order-first">
              <Badge change={c} state={c.state} />
            </td>
            {withCheck && <td className="py-2 pr-3 align-top">{c.service_id ? <Link to={`/services/${c.service_id}`} className="hover:underline">{c.service}</Link> : c.service || 'Host check'}</td>}
            <td className="py-2 align-top max-md:order-last max-md:basis-full">
              <span className="line-clamp-2 break-words text-muted">{c.output}</span>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

/** When checks changed state, newest first. `service`: only this one; 0 for
 * the host check; everything without. */
export function StateChanges({ host, service }: { host: number; service?: number }) {
  return (
    <PastBox<StateChange> host={host} what="history" service={service} name="state changes" empty={NONE}>
      {(rows) => <Rows rows={rows} withCheck={service === undefined} />}
    </PastBox>
  )
}

/** The newest few, without those still being retried. */
export function RecentEvents({ host }: { host: number }) {
  const path = `/hosts/${host}/history?limit=8&hard=true`
  const recent = useQuery({ queryKey: ['host', host, 'history', path], queryFn: ({ signal }) => api<PageOf<StateChange>>('GET', path, undefined, signal), meta: LIVE })
  if (recent.isPending) return <div className="h-24 animate-pulse rounded bg-raised" />
  if (recent.isError && !recent.data) return <ErrorState error={recent.error} what="the state changes" onRetry={() => void recent.refetch()} />
  if (recent.data.items.length === 0) return <p className="text-sm text-muted">{NONE}</p>
  return (
    <div className="overflow-x-auto">
      <Rows rows={recent.data.items} withCheck />
    </div>
  )
}
