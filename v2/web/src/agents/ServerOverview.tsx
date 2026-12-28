import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { useOffers } from '../devices/offers'
import { useDeviceValues } from '../devices/ports'
import { Chart } from '../graphs/Chart'
import { useGraphData, type GraphLines, type GraphSpan, type GraphValue } from '../graphs/graphs'
import { useWindow } from '../graphs/use-window'
import type { PastProblem } from '../host/host'
import { LatestEvents } from '../host/LatestEvents'
import { bits, formatValue } from '../status/graph'
import type { ServiceStatus } from '../status/types'
import { bytes } from '../system/health'
import { Card, cx } from '../ui'
import { checkOf, flowsOf, valueOf, type Server } from './server'

interface ServerOverviewProps {
  host: number
  server: Server
  services: ServiceStatus[] | undefined
  problems: PastProblem[] | undefined
  onTab: (tab: string) => void
}

/** A server at a glance: four numbers, a day of the two that move, and what
 * happened. Everything else has a tab. */
export function ServerOverview({ host, server, services, problems, onTab }: ServerOverviewProps) {
  const [from, to] = useWindow(24, null)
  const values = useQuery({ queryKey: ['graphs', 'values', 'host', host], queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?host=${host}`, undefined, signal) })
  const picked = ['cpu_pct', 'memory_pct'].flatMap((m) => values.data?.find((v) => v.device && v.metric === m && v.instance === '') ?? [])
  const data = useGraphData(picked.map((v) => v.id), from, to)
  const offers = useOffers(host).data?.offers ?? []
  // A mark for each problem of the server would be on both all day long.
  const own = (metric: string) => data.data?.spans.filter((s) => s.kind === 'downtime' || s.what === checkOf(metric, '', offers, services ?? [])?.name)
  const graph = { data: data.data, error: values.error ?? data.error, loading: values.isPending || (picked.length > 0 && data.isPending) }
  return (
    <div className="grid gap-4">
      <Tiles host={host} server={server} services={services} />
      <div className="grid gap-4 lg:grid-cols-2">
        <DayGraph title="CPU" metric="cpu_pct" spans={own('cpu_pct')} {...graph} />
        <DayGraph title="Memory" metric="memory_pct" spans={own('memory_pct')} {...graph} />
      </div>
      <Card
        title="Latest events"
        actions={
          <button type="button" className="text-brand hover:underline" onClick={() => onTab('history')}>
            All history
          </button>
        }
      >
        <LatestEvents problems={problems} />
      </Card>
    </div>
  )
}

const LEVELS = { critical: ['✕ ', 'text-crit'], warning: ['▲ ', 'text-warn'] } as Record<string, [string, string]>

function Tiles({ host, server, services = [] }: { host: number; server: Server; services?: ServiceStatus[] }) {
  const values = useDeviceValues(host).data
  const offers = useOffers(host).data?.offers ?? []
  const state = (metric: string, instance = '') => checkOf(metric, instance, offers, services)?.state
  const cpu = valueOf(values, 'cpu_pct')
  const [memory, used, total] = ['memory_pct', 'memory_used', 'memory_total'].map((m) => valueOf(values, m)?.value)
  // The fullest, but one in trouble before one that may be that full.
  const rank = (name: string) => ['warning', 'critical'].indexOf(state('storage_pct', name) ?? '')
  const disk = [...server.disks].sort((a, b) => rank(b.name) - rank(a.name) || b.percent - a.percent)[0]
  const cards = flowsOf(values ?? [], ['network_in', 'network_out'])
  const all = (metric: string) => cards.reduce((n, c) => n + (c.now[metric] ?? 0), 0)
  return (
    <ul className="grid grid-cols-2 gap-3 empty:hidden lg:grid-cols-4 lg:gap-4" aria-label="At a glance">
      {cpu?.value != null && (
        <GlanceTile name="CPU" to="graphs" value={formatValue(Math.round(cpu.value), '%')} state={state('cpu_pct')}>
          {cpu.high !== null && `highest in 24 h ${formatValue(Math.round(cpu.high), '%')}`}
        </GlanceTile>
      )}
      {memory != null && (
        <GlanceTile name="Memory" to="graphs" value={formatValue(Math.round(memory), '%')} state={state('memory_pct')}>
          {used != null && total != null && `${bytes(used)} of ${bytes(total)}`}
        </GlanceTile>
      )}
      {disk && (
        <GlanceTile name={server.disks.length > 1 ? 'Fullest disk' : 'Disk'} to="disks" value={formatValue(Math.round(disk.percent), '%')} state={state('storage_pct', disk.name)}>
          <span className="break-all">{disk.name}</span>
          {disk.used_bytes !== null && disk.total_bytes !== null && `, ${bytes(Math.max(0, disk.total_bytes - disk.used_bytes))} left`}
        </GlanceTile>
      )}
      {cards.length > 0 && (
        <GlanceTile name="Network" to="network" value={`${bits(all('network_in'))} in`}>
          {bits(all('network_out'))} out
        </GlanceTile>
      )}
    </ul>
  )
}

/** One number; it opens the tab with the rest. */
function GlanceTile({ name, to, value, state = '', children }: { name: string; to: string; value: string; state?: string; children: ReactNode }) {
  const [mark, color] = LEVELS[state] ?? ['', '']
  return (
    <li className="min-w-0">
      <Link to={`?tab=${to}`} replace className="block h-full rounded-xl border border-line bg-surface px-4 py-3.5 hover:border-brand sm:px-5">
        <span className="block text-sm text-muted">{name}</span>
        <span className={cx('block text-xl font-semibold tabular-nums sm:text-2xl', color)}>
          <span aria-hidden>{mark}</span>
          {value}
        </span>
        <span className="block text-sm text-muted">{children}</span>
      </Link>
    </li>
  )
}

interface DayGraphProps {
  title: string
  metric: string
  /** Its own problems, and planned downtime. */
  spans: GraphSpan[] | undefined
  data: GraphLines | undefined
  error: Error | null
  loading: boolean
}

function DayGraph({ title, metric, spans, data, error, loading }: DayGraphProps) {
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
        <Chart title={title} lines={[line]} from={data.from} to={data.to} step={data.step} spans={spans} height={208} draw="area" upTo={100} />
      )}
    </Card>
  )
}
