import { useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { Chart } from '../graphs/Chart'
import { COLORS, useGraphData, type GraphLine, type GraphValue } from '../graphs/graphs'
import { useWindow } from '../graphs/use-window'
import { formatValue, metricName } from '../status/graph'
import { LONG_SPANS } from '../status/spans'
import { SpanPicker } from '../status/SpanPicker'
import { Button, Card, Select, cx } from '../ui'
import { shareOf, views, type PortView } from './port-views'
import type { Port } from './ports'

/** What goes through a port over time. */
export function PortTraffic({ host, port }: { host: number; port: Port }) {
  const [hours, setHours] = useState(24)
  const [between, setBetween] = useState<[number, number] | null>(null)
  const [picked, setPicked] = useState<PortView['key']>('bits')
  const [from, to] = useWindow(hours, between)
  const values = useQuery({ queryKey: ['graphs', 'values', 'host', host, 'port', port.id], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}&port=${port.id}`, undefined, signal) })
  const there = useMemo(() => views(values.data ?? [], port), [values.data, port])
  const view = there.find((v) => v.key === picked) ?? there[0]
  const ids = view?.values.map((v) => v.id) ?? []
  const data = useGraphData(ids, from, to)
  const lines = (data.data?.lines ?? []).filter((l) => ids.includes(l.id)).map((l): GraphLine => (view?.key === 'share' ? shareOf(l, port.speed_bps ?? 0) : l))
  const measured = lines.some((l) => l.points.length > 0)
  return (
    <Card
      title={view && ['light', 'optic', 'power'].includes(view.key) ? view.name : 'Traffic'}
      actions={
        ids.length > 0 && (
          <Link to={`/graphs?values=${ids.join()}&${between ? `from=${from}&to=${to}` : `hours=${hours}`}`} className="text-brand hover:underline">
            Open in Graphs
          </Link>
        )
      }
    >
      <div className="mb-3 flex flex-wrap items-end gap-3">
        <SpanPicker
          spans={LONG_SPANS}
          hours={between ? null : hours}
          onChange={(h) => {
            setBetween(null)
            setHours(h)
          }}
        />
        {between && <Button size="sm" onClick={() => setBetween(null)}>Zoom out</Button>}
        {there.length > 1 && view && (
          <div className="ml-auto">
            <Select label="Show" value={view.key} onChange={(e) => setPicked(e.target.value as PortView['key'])} options={there.map((v) => ({ value: v.key, label: v.name }))} />
          </div>
        )}
      </div>
      {values.isError || data.isError ? (
        <p className="text-sm text-muted">The graph could not be loaded: {(values.error ?? data.error)?.message}</p>
      ) : values.isPending || (ids.length > 0 && !data.data) ? (
        <div className="h-60 animate-pulse rounded bg-raised" />
      ) : !data.data || !measured ? (
        <p className="flex h-60 items-center justify-center text-sm text-muted">Nothing measured in this time. A new port shows its first traffic after about ten minutes.</p>
      ) : (
        <div className={cx(data.isPlaceholderData && 'opacity-60')}>
          <Chart title={port.name} lines={lines} from={data.data.from} to={data.data.to} step={data.data.step} spans={data.data.spans} draw={view?.key === 'bits' ? 'area' : 'line'} fit={view?.key === 'light' || view?.key === 'optic'} onZoom={(a, b) => setBetween([a, b])} />
          <ul className="mt-2 flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted">
            {lines.map((l, i) => (
              <li key={l.id} className="flex items-center gap-1.5">
                <span className={cx('h-0.5 w-3 bg-current', COLORS[i])} aria-hidden />
                {metricName({ metric: l.metric, instance: '' })}
                {l.average !== null && l.high !== null && `: average ${formatValue(l.average, l.unit)}, highest ${formatValue(l.high, l.unit)}`}
              </li>
            ))}
          </ul>
        </div>
      )}
    </Card>
  )
}
