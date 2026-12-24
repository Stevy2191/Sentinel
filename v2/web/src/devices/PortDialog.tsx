import { useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import { bits } from '../status/graph'
import { Graph } from '../status/Graph'
import { SPANS } from '../status/spans'
import { SpanPicker } from '../status/SpanPicker'
import type { GraphData } from '../status/types'
import { Modal, cx } from '../ui'
import { PortState } from './PortState'
import { portState, type Port } from './ports'

const FIRST = ['port.in', 'port.out']
const TROUBLE = ['port.in_errors', 'port.out_errors', 'port.in_discards', 'port.out_discards']

/** One port: what it is, and its traffic over time. */
export function PortDialog({ host, port, onClose }: { host: number; port: Port; onClose: () => void }) {
  const [hours, setHours] = useState(24)
  const path = `/hosts/${host}/ports/${port.id}/graph?hours=${hours}`
  const graph = useQuery({ queryKey: ['graph', path], queryFn: ({ signal }) => api<GraphData>('GET', path, undefined, signal), placeholderData: keepPreviousData, staleTime: 60_000, meta: LIVE })
  const of = (metrics: string[]) => metrics.flatMap((m) => graph.data?.series.find((s) => s.metric === m && s.points.length > 0) ?? [])
  const wrong = of(TROUBLE).filter((s) => s.points.some(([, v]) => v > 0))
  const drawn = [...of(FIRST), ...wrong]
  const rows: Array<[string, string | null]> = [
    ['Description', port.description || null],
    ['Long name', port.long_name !== port.name ? port.long_name : null],
    ['Speed', port.speed_bps ? `${bits(port.speed_bps)}${port.duplex ? `, ${port.duplex} duplex` : ''}` : null],
    ['VLAN', port.vlan !== null ? String(port.vlan) : null],
    ['Tagged VLANs', port.tagged_vlans || null],
    ['MAC address', port.mac],
  ]
  return (
    <Modal open onClose={onClose} title={port.name} size="lg">
      <div className="space-y-5">
        <PortState state={portState(port)} />
        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm">
          {rows
            .filter(([, v]) => v)
            .map(([k, v]) => (
              <div key={k} className="contents">
                <dt className="text-muted">{k}</dt>
                <dd className="break-words">{v}</dd>
              </div>
            ))}
        </dl>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h3 className="text-sm font-semibold">Traffic, {SPANS.find((s) => s.hours === hours)?.name}</h3>
          <SpanPicker hours={hours} onChange={setHours} />
        </div>
        {graph.isPending ? (
          <div className="h-56 animate-pulse rounded bg-raised" />
        ) : graph.isError ? (
          <p className="text-sm text-muted">The graph could not be loaded: {graph.error.message}</p>
        ) : drawn.length === 0 ? (
          <p className="text-sm text-muted">Nothing measured in this time. A new port shows its first traffic after about ten minutes.</p>
        ) : (
          <div className={cx('grid gap-6', graph.isPlaceholderData && 'opacity-60')}>
            {drawn.map((s) => (
              <Graph key={s.metric} series={{ ...s, instance: '' }} from={graph.data.from} to={graph.data.to} height={160} />
            ))}
          </div>
        )}
      </div>
    </Modal>
  )
}
