import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router'
import { api } from '../api/client'
import { PageHeader } from '../app/PageHeader'
import { ErrorState } from '../feedback/ErrorState'
import { bytes, checkRate, count, fullness, lag, rate, STATE, uptime, usedPct, type SystemHealth } from '../system/health'
import { Sparkline } from '../status/Sparkline'
import type { GraphData } from '../status/types'
import { Card, cx } from '../ui'
import { Chip } from '../ui/Chip'

/** How Sentinel itself is doing. */
export function System() {
  const health = useQuery({ queryKey: ['system-health'], queryFn: ({ signal }) => api<SystemHealth>('GET', '/system/health', undefined, signal), refetchInterval: 15_000 })
  const h = health.data
  return (
    <div className="space-y-4">
      <PageHeader title="System health" detail={h ? `Sentinel ${h.version} · up ${uptime(h.uptime_seconds)}` : 'How Sentinel itself is doing.'} />
      {/* What was read last stays, with the reason it is no longer fresh. */}
      {health.isError && <ErrorState error={health.error} what="how Sentinel is doing" onRetry={() => void health.refetch()} />}
      {health.isPending && <div className="h-96 animate-pulse rounded-xl bg-surface" />}
      {h && <Health h={h} />}
    </div>
  )
}

function Health({ h }: { h: SystemHealth }) {
  const checks = checkRate(h.checks_per_second)
  const past = useQuery({ queryKey: ['system-health', 'history'], queryFn: ({ signal }) => api<GraphData>('GET', '/system/health/history', undefined, signal), refetchInterval: 300_000 })
  const { cpu_pct: cpu, cpus, load_1m: load, memory, disk } = h.machine
  const line = (metric: string, name: string) => {
    const s = past.data?.series.find((x) => x.metric === metric)
    return past.data && s && s.points.length > 1 ? <Sparkline points={s.points} from={past.data.from} to={past.data.to} name={`${name}, last 24 hours`} /> : null
  }
  const refused = h.intake?.refused ?? 0
  return (
    <>
      <dl className="grid gap-4 md:grid-cols-3">
        <Tile name="CPU" value={cpu === null ? '…' : `${Math.round(cpu)}%`} graph={line('cpu_pct', 'CPU')}>
          {cpu === null ? 'Known after two minutes' : [cpus !== null && count(cpus, 'core'), load !== null && `load ${load.toFixed(2)}`].filter(Boolean).join(', ')}
        </Tile>
        <Tile name="Memory" value={memory ? `${Math.round(usedPct(memory))}%` : 'Not known'} level={memory ? fullness(usedPct(memory), 90) : 'ok'} graph={line('memory_pct', 'Memory')}>
          {memory && `${bytes(memory.free_bytes)} free of ${bytes(memory.total_bytes)}`}
        </Tile>
        <Tile name="Disk" value={disk ? `${Math.round(usedPct(disk))}%` : 'Not known'} level={disk ? fullness(usedPct(disk), 80, 90) : 'ok'} graph={line('disk_used_pct', 'Disk')}>
          {disk && `${bytes(disk.free_bytes)} free of ${bytes(disk.total_bytes)}`}
        </Tile>
      </dl>
      <dl className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <Tile name={checks.name} value={checks.value}>
          {count(h.monitored.services, 'service')} on {count(h.monitored.hosts, 'host')}
        </Tile>
        <Tile name="Checks start late by" value={h.poll_lag ? lag(h.poll_lag.p95_ms) : 'Off'}>
          {h.poll_lag ? `95 of 100 are quicker; the latest was ${lag(h.poll_lag.max_ms)}` : 'Checks are turned off'}
        </Tile>
        <Tile name="Results per minute" value={rate(h.results_per_minute)}>
          {refused === 0 ? 'None refused' : `▲ ${refused.toLocaleString('en-US')} refused since the start`}
        </Tile>
        <Tile name="Database" value={bytes(h.storage.database_bytes)}>
          {h.storage.growth_per_day === null ? 'Growth shows after a day' : `${h.storage.growth_per_day < 0 ? '' : '+'}${bytes(h.storage.growth_per_day)} in the last day`}
        </Tile>
      </dl>
      <div className="grid items-start gap-4 xl:grid-cols-2">
        <section aria-labelledby="parts" className="min-w-0 rounded-xl border border-line bg-surface">
          <h2 id="parts" className="px-5 pb-2 pt-4 font-semibold">
            Parts
          </h2>
          <table className="w-full text-sm" aria-labelledby="parts">
            <thead className="sr-only">
              <tr>
                <th>Part</th>
                <th>State</th>
                <th>Detail</th>
              </tr>
            </thead>
            <tbody>
              {h.components.map((c) => (
                <tr key={c.part} className="border-t border-line/60">
                  <td className="whitespace-nowrap py-2.5 pl-5 pr-3">{c.part}</td>
                  <td className="px-3 py-2.5">
                    <Chip kind={STATE[c.state].kind}>
                      {STATE[c.state].icon} {STATE[c.state].name}
                    </Chip>
                  </td>
                  <td className="py-2.5 pl-3 pr-5">{c.detail}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
        <Card title="Storage">
          <dl className="grid grid-cols-[9rem_1fr] gap-x-4 gap-y-2 text-sm">
            <Row name="Database">{bytes(h.storage.database_bytes)}</Row>
            <Row name="Measurements">{bytes(h.storage.metrics_bytes)}</Row>
            <Row name="A year from now">{h.storage.growth_per_day === null ? 'Known after a day' : `About ${bytes(Math.max(h.storage.database_bytes, h.storage.database_bytes + h.storage.growth_per_day * 365))} at this pace, before old data is compressed`}</Row>
            <Row name="Read from memory">{h.storage.cache_hit_pct === null ? 'Not known yet' : `${h.storage.cache_hit_pct.toFixed(1)}%`}</Row>
          </dl>
          <p className="mt-3 text-sm text-muted">
            How long data is kept is in{' '}
            <Link to="/admin/settings" className="text-brand hover:underline">
              Settings
            </Link>
            .
          </p>
        </Card>
      </div>
      {h.host_id !== null && (
        <p className="text-sm text-muted">
          Sentinel watches itself: each part is also a service on{' '}
          <Link to={`/hosts/${h.host_id}`} className="text-brand hover:underline">
            its own host
          </Link>
          , which opens a problem when one struggles.
        </p>
      )}
    </>
  )
}

const LEVEL = { ok: '', warn: 'text-warn', crit: 'text-crit' }

function Tile({ name, value, level = 'ok', graph, children }: { name: string; value: string; level?: keyof typeof LEVEL; graph?: ReactNode; children: ReactNode }) {
  return (
    <div className="rounded-xl border border-line bg-surface p-5">
      <dt className="text-sm text-muted">{name}</dt>
      <dd>
        <span className={cx('block text-3xl font-semibold tabular-nums', LEVEL[level])}>
          {level !== 'ok' && <span aria-hidden>▲ </span>}
          {value}
        </span>
        <span className="text-sm text-muted">{children}</span>
        {graph}
      </dd>
    </div>
  )
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{name}</dt>
      <dd>{children}</dd>
    </>
  )
}
