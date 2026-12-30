import { Chart } from '../graphs/Chart'
import type { GraphLines, GraphSpan } from '../graphs/graphs'
import { formatValue } from '../status/graph'
import { Card } from '../ui'

interface DayGraphProps {
  title: string
  metric: string
  /** Its own problems, and planned downtime. */
  spans: GraphSpan[] | undefined
  data: GraphLines | undefined
  error: Error | null
  loading: boolean
  /** The top of the scale; a percentage without it. */
  upTo?: number | null
}

/** One line over the last day. */
export function DayGraph({ title, metric, spans, data, error, loading, upTo = 100 }: DayGraphProps) {
  const line = data?.lines.find((l) => l.metric === metric)
  const last = line?.points[line.points.length - 1]
  return (
    <Card title={title} detail="last 24 hours" actions={line && last && <strong className="font-semibold tabular-nums">{formatValue(Math.round(last[1]), line.unit)}</strong>}>
      {error && !data ? (
        <p className="text-sm text-muted">The graph could not be loaded: {error.message}</p>
      ) : loading ? (
        <div className="h-52 animate-pulse rounded bg-raised" />
      ) : !data || !line || !last ? (
        <p className="flex h-52 items-center justify-center text-sm text-muted">Nothing measured yet.</p>
      ) : (
        <Chart title={title} lines={[line]} from={data.from} to={data.to} step={data.step} spans={spans} height={208} draw="area" upTo={upTo ?? undefined} />
      )}
    </Card>
  )
}
