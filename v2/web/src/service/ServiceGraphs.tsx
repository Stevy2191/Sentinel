import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { Graph, type Trouble } from '../status/Graph'
import { SPANS } from '../status/spans'
import { SpanPicker } from '../status/SpanPicker'
import type { GraphData } from '../status/types'
import { Card, cx } from '../ui'
import { limitsOf } from './kinds'
import type { Service } from './service'

/** What a service measured. */
export const ServiceGraphs = ({ service }: { service: Service }) => <CheckGraphs of={`services/${service.id}`} service={service} />

interface CheckGraphsProps {
  /** `services/12`, or `hosts/7` for a host's own check. */
  of: string
  service?: Service
  /** How far back it starts out. */
  start?: number
  /** Marks when something was wrong; without measurements there is no card. */
  trouble?: Trouble
}

/** What a check measured, one graph for each measurement. */
export function CheckGraphs({ of, service, start = 24, trouble }: CheckGraphsProps) {
  const [hours, setHours] = useState(start)
  const path = `/status/${of}/graph?hours=${hours}`
  const graph = useQuery({
    queryKey: ['graph', path],
    queryFn: ({ signal }) => api<GraphData>('GET', path, undefined, signal),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
    meta: LIVE,
  })
  const drawn = graph.data?.series.filter((s) => s.points.length > 0) ?? []
  if (trouble && hours === start && graph.data && !graph.isPlaceholderData && drawn.length === 0) return null
  return (
    <Card
      title="Graphs"
      detail={SPANS.find((s) => s.hours === hours)?.name}
      actions={<SpanPicker hours={hours} onChange={setHours} />}
    >
      {graph.isPending ? (
        <div className="h-56 animate-pulse rounded bg-raised" />
      ) : graph.isError ? (
        <p className="text-sm text-muted">The graph could not be loaded: {graph.error.message}</p>
      ) : drawn.length === 0 ? (
        <p className="text-sm text-muted">Nothing measured in this time.</p>
      ) : (
        <div className={cx('grid gap-6', graph.isPlaceholderData && 'opacity-60')}>
          {drawn.map((s) => (
            <Graph key={s.metric + s.instance} series={s} from={graph.data.from} to={graph.data.to} limits={service && limitsOf(service.kind, service.params, s.metric)} trouble={trouble} />
          ))}
        </div>
      )}
    </Card>
  )
}
