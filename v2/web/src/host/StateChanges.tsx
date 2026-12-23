import { useInfiniteQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import { StateBadge } from '../status/StateBadge'
import { HOST_STATES, SERVICE_STATES } from '../status/states'
import { Time } from '../time/Time'
import { Button } from '../ui'
import type { StateChange } from './host'

/** The stored state as a badge. */
function Badge({ change, state }: { change: StateChange; state: string }) {
  const key = state.toLowerCase()
  if (change.service === '' && key in HOST_STATES) return <StateBadge of="host" state={key as keyof typeof HOST_STATES} soft={change.state_type === 'soft'} />
  if (key in SERVICE_STATES) return <StateBadge of="service" state={key as keyof typeof SERVICE_STATES} soft={change.state_type === 'soft'} />
  return <>{state}</>
}

interface StateChangesProps {
  host: number
  /** Only this service; 0 for the host check; everything without. */
  service?: number
  /** Rows at first, and per "Show older". */
  size?: number
  /** Only the newest few; no button for more. */
  short?: boolean
}

/** When checks changed state, newest first. */
export function StateChanges({ host, service, size = 50, short }: StateChangesProps) {
  const base = `/hosts/${host}/history?limit=${size}${service === undefined ? '' : `&service_id=${service}`}${short ? '&hard=true' : ''}`
  const changes = useInfiniteQuery({
    queryKey: ['host', host, 'history', base],
    queryFn: ({ pageParam, signal }) => api<StateChange[]>('GET', `${base}${pageParam ? `&before=${pageParam}` : ''}`, undefined, signal),
    initialPageParam: 0,
    getNextPageParam: (last) => (last.length === size ? last[last.length - 1]?.id : undefined),
    meta: LIVE,
  })
  if (changes.isPending) return <div className="h-24 animate-pulse rounded bg-raised" />
  if (changes.isError && !changes.data) return <ErrorState error={changes.error} what="the state changes" onRetry={() => void changes.refetch()} />
  const rows = changes.data.pages.flat()
  if (rows.length === 0) return <p className="text-sm text-muted">Nothing has changed state yet.</p>
  return (
    <>
      <div className="overflow-x-auto">
        <table className="w-full text-sm" aria-label="State changes">
          <thead className="text-left text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pr-3 font-medium">When</th>
              <th className="py-2 pr-3 font-medium">State</th>
              {service === undefined && <th className="py-2 pr-3 font-medium">Check</th>}
              <th className="py-2 font-medium">Output</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((c) => (
              <tr key={c.id} className="border-b border-line/60 last:border-0">
                <td className="py-2 pr-3 align-top text-muted">
                  <Time at={c.at} />
                </td>
                <td className="py-2 pr-3 align-top">
                  <Badge change={c} state={c.state} />
                </td>
                {service === undefined && <td className="py-2 pr-3 align-top">{c.service_id ? <Link to={`/services/${c.service_id}`} className="hover:underline">{c.service}</Link> : c.service || 'Host check'}</td>}
                <td className="py-2 align-top">
                  <span className="line-clamp-2 break-words text-muted">{c.output}</span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {!short && changes.hasNextPage && (
        <Button size="sm" className="mt-3" busy={changes.isFetchingNextPage} onClick={() => void changes.fetchNextPage()}>
          Show older
        </Button>
      )}
    </>
  )
}
