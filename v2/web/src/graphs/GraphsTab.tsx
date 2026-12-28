import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { busiest, usePorts } from '../devices/ports'
import { EmptyState } from '../feedback/EmptyState'
import { ErrorState } from '../feedback/ErrorState'
import { LONG_SPANS } from '../status/spans'
import { SpanPicker } from '../status/SpanPicker'
import { Button, Card, cx } from '../ui'
import { Chart } from './Chart'
import { COLORS, defaultLayout, useGraphData, valueName, type GraphValue, type Layout } from './graphs'
import { useWindow } from './use-window'

/** Ports drawn without being asked for. */
const BUSY = 6

interface GraphsTabProps {
  host: number
  device: boolean
  /** On the Graphs page itself. */
  compact?: boolean
  /** Only these, below something else about them. */
  only?: (v: GraphValue) => boolean
}

/** What is measured on a host, laid out by itself. */
export function GraphsTab({ host, device, compact, only }: GraphsTabProps) {
  const [hours, setHours] = useState(24)
  const [between, setBetween] = useState<[number, number] | null>(null)
  const [from, to] = useWindow(hours, between)
  const values = useQuery({ queryKey: ['graphs', 'values', 'host', host], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}`, undefined, signal) })
  const ports = usePorts(host, device)
  if (values.isError) return <ErrorState error={values.error} what="the graphs" onRetry={() => void values.refetch()} />
  if (values.isPending || (device && ports.isPending)) return <div className="h-60 animate-pulse rounded-xl bg-raised" />
  const busy = busiest(ports.data ?? [], BUSY).map((p) => p.name || p.long_name)
  const layout = defaultLayout(only ? values.data.filter(only) : values.data, busy)
  if (layout.length === 0 && only) return null
  if (layout.length === 0) return <EmptyState title="Nothing measured yet">Graphs appear a few minutes after the first check.</EmptyState>
  const time = between ? `from=${from}&to=${to}` : `hours=${hours}`
  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <SpanPicker
          spans={LONG_SPANS}
          hours={between ? null : hours}
          onChange={(h) => {
            setBetween(null)
            setHours(h)
          }}
        />
        {between && <Button size="sm" onClick={() => setBetween(null)}>Zoom out</Button>}
      </div>
      <div className="grid gap-4 xl:grid-cols-2">
        {layout.map((g) => (
          <OneGraph key={g.title + (g.values[0]?.id ?? '')} compact={compact} graph={g} from={from} to={to} time={time} onZoom={(a, b) => setBetween([a, b])} />
        ))}
      </div>
    </div>
  )
}

function OneGraph({ compact, graph, from, to, time, onZoom }: { compact?: boolean; graph: Layout; from: number; to: number; time: string; onZoom: (from: number, to: number) => void }) {
  const ids = graph.values.map((v) => v.id)
  const data = useGraphData(ids, from, to)
  const lines = data.data?.lines ?? []
  return (
    <Card
      title={graph.title}
      actions={
        <Link to={`/graphs?host=${graph.values[0]?.host_id}&values=${ids.join()}&${time}`} className="text-brand hover:underline">
          {compact ? 'Open' : 'Open in Graphs'}
        </Link>
      }
    >
      {data.isError ? (
        <p className="text-sm text-muted">The graph could not be loaded: {data.error.message}</p>
      ) : !data.data ? (
        <div className="h-48 animate-pulse rounded bg-raised" />
      ) : lines.every((l) => l.points.length === 0) ? (
        <p className="flex h-48 items-center justify-center text-sm text-muted">Nothing measured in this time.</p>
      ) : (
        <div className={cx(data.isPlaceholderData && 'opacity-60')}>
          <Chart title={graph.title} lines={lines} from={data.data.from} to={data.data.to} step={data.data.step} spans={data.data.spans} height={192} onZoom={onZoom} />
          {lines.length > 1 && (
            <ul className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted">
              {lines.map((l, i) => (
                <li key={l.id} className="flex items-center gap-1.5">
                  <span className={cx('h-0.5 w-3 bg-current', COLORS[i])} aria-hidden />
                  {valueName(l)}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </Card>
  )
}
