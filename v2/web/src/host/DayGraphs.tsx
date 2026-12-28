import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { useGraphData, type GraphValue } from '../graphs/graphs'
import { useWindow } from '../graphs/use-window'
import { metricName } from '../status/graph'
import { MiniGraph } from '../status/MiniGraph'
import { Card, cx } from '../ui'
import type { HostKind } from './host-kinds'
import { dayValues } from './day-values'

interface DayGraphsProps {
  host: number
  kind: HostKind
  /** Two rows of graphs, when the page has room for them. */
  roomy: boolean
  onAll: () => void
}

/** The few values that say most about a host, over the last day. They take
 * the height that is left in their column. */
export function DayGraphs({ host, kind, roomy, onAll }: DayGraphsProps) {
  const [from, to] = useWindow(24, null)
  const values = useQuery({ queryKey: ['graphs', 'values', 'host', host], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}`, undefined, signal) })
  const picked = dayValues(kind, values.data ?? [])
  const data = useGraphData(picked.map((v) => v.id), from, to)
  const drawn = data.data?.lines.filter((l) => l.points.length > 0) ?? []
  const error = values.error ?? data.error
  const loading = values.isPending || (picked.length > 0 && data.isPending)
  return (
    <Card
      tight
      title="Last 24 hours"
      // With nothing to draw it stays small.
      className={cx('flex flex-col', (loading || drawn.length > 0) && 'flex-1')}
      actions={
        <button type="button" className="text-brand hover:underline" onClick={onAll}>
          All graphs
        </button>
      }
    >
      {error && !data.data ? (
        <p className="text-sm text-muted">The graphs could not be loaded: {error.message}</p>
      ) : loading ? (
        <div className="min-h-20 flex-1 animate-pulse rounded bg-raised" />
      ) : drawn.length === 0 ? (
        <p className="text-sm text-muted">Nothing measured yet.</p>
      ) : (
        <div className={cx('grid flex-1 auto-rows-fr gap-x-6 gap-y-4', drawn.length > 1 ? 'sm:grid-cols-2' : 'max-h-72', drawn.length === 3 ? 'xl:grid-cols-3' : !roomy && drawn.length > 3 && 'xl:grid-cols-4')}>
          {drawn.map((l) => (
            <MiniGraph key={l.id} series={{ ...l, instance: '' }} from={from} to={to} label={l.service && !l.device ? `${l.service}: ${metricName({ metric: l.metric, instance: '' }).toLowerCase()}` : undefined} fill />
          ))}
        </div>
      )}
    </Card>
  )
}
