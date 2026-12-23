import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { Graph, type Trouble } from '../status/Graph'
import type { GraphData } from '../status/types'
import { Card, cx } from '../ui'
import { limitsOf } from './kinds'
import type { Service } from './service'

const SPANS = [
  { hours: 1, label: '1 h', name: 'last hour' },
  { hours: 6, label: '6 h', name: 'last 6 hours' },
  { hours: 24, label: '24 h', name: 'last 24 hours' },
  { hours: 168, label: '7 d', name: 'last 7 days' },
  { hours: 720, label: '30 d', name: 'last 30 days' },
]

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
      actions={
        <div role="group" aria-label="How far back" className="flex gap-1">
          {SPANS.map((s) => (
            <button
              key={s.hours}
              type="button"
              aria-pressed={s.hours === hours}
              title={`The ${s.name}`}
              onClick={() => setHours(s.hours)}
              className={cx('h-8 rounded-md px-3 text-sm', s.hours === hours ? 'bg-primary text-on-primary' : 'border border-line bg-raised hover:bg-raised/70')}
            >
              {s.label}
            </button>
          ))}
        </div>
      }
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
